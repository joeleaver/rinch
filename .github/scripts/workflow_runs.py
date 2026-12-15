#!/usr/bin/env python3
"""On which events and refs each workflow job runs, read from the workflows.

`test_ci_caches.py` uses it to find, without a hand-written list, the jobs a
pull request runs and the jobs a push or the schedule runs, and so which
cache entries a pull request can read (#3609). It reads the workflows'
triggers (`on:`), the reusable-workflow calls (`uses: ./.github/workflows/…`,
whose jobs run in the caller's event), and each job's own `if:`.

A job's `if:` is evaluated with three-valued logic: what the event and ref
decide (`github.event_name`, `github.ref`, a pull request's
`github.event.pull_request.base.ref`) is known, anything else (labels,
`needs`, the event's action) is unknown. So every context comes out as
"surely runs" (True), "never runs" (False) or "may run" (None). Callers pick
the side that keeps their check strict: a pull-request job counts if it may
run; a saving push job counts only if it surely runs.

Two things are deliberately not modelled. `paths`/`paths-ignore` filters
skip only a run whose changes cannot matter, and the next push that does
matter saves, so a filtered push still counts as one that runs. A
`workflow_dispatch` is a person's choice and saves nothing anyone relies on.
And it stops at the job: a step's own `if:` is not read, so a step counts as
run wherever its job runs (`perf.yml`'s `seed-cache` installs its packages
only when its cargo cache missed, and so saves their `.deb` entry on the runs
that rebuild, not on every push).
"""

import re

# The repository's default branch: a pull request's cache scope falls back to
# its base branch and then to this one, and `schedule` runs on it.
DEFAULT_BRANCH = "develop"

UNKNOWN = None  # The third truth value, and an unknown operand.
_NULL = object()  # GitHub's `null`, unlike an unknown value.


def _top_block(wf, key):
    m = re.search(r"(?ms)^%s:\n(.*?)(?=^\S|\Z)" % re.escape(key), wf)
    return m.group(1) if m else ""


def _branches(body):
    """A trigger's `branches:` filter, or ["*"] when it has none. Filters this
    does not model (`branches-ignore`, `tags`, patterns) are refused rather
    than misread."""
    for unread in ("branches-ignore", "tags", "tags-ignore"):
        if re.search(r"(?m)^ +%s:" % unread, body):
            raise ValueError(f"`{unread}:` is not modelled; teach workflow_runs.py to read it")
    m = re.search(r"(?m)^ +branches: *\[(.*?)\]", body)
    if m:
        names = [b.strip().strip("'\"") for b in m.group(1).split(",") if b.strip()]
    else:
        m = re.search(r"(?m)^( +)branches: *\n((?:\1  - .*\n?)+)", body)
        if not m:
            return ["*"]
        names = [ln.split("-", 1)[1].strip().strip("'\"") for ln in m.group(2).splitlines()]
    if any(re.search(r"[*?\[!+]", n) for n in names):
        raise ValueError(f"branch patterns {names} are not modelled; teach workflow_runs.py to read them")
    return names


def triggers(wf):
    """The contexts a workflow's own `on:` starts it in, as dicts with `event`
    and either `ref` (a push or the schedule) or `base` (a pull request)."""
    out = []
    for event, body in re.findall(r"(?ms)^  ([\w-]+):(.*?)(?=^  [\w-]+:|\Z)", _top_block(wf, "on")):
        if event == "pull_request":
            out += [{"event": event, "base": b} for b in _branches(body)]
        elif event == "push":
            out += [{"event": event, "ref": b} for b in _branches(body)]
        elif event == "schedule":
            out.append({"event": event, "ref": DEFAULT_BRANCH})
    return out


def job_if(text):
    """A job's `if:` (4-space indent), folded scalars joined, `${{ }}` removed."""
    m = re.search(r"(?m)^    if: *(.*)$", text)
    if not m:
        return ""
    value = m.group(1).strip()
    if value in (">-", ">", "|", "|-"):
        rest = text[m.end() + 1:]
        value = " ".join(ln.strip() for ln in re.match(r"(?:      .*(?:\n|$))*", rest).group(0).splitlines())
    em = re.fullmatch(r"\$\{\{\s*(.*?)\s*\}\}", value)
    return em.group(1) if em else value


# ---- The expression language, as far as the workflows' job conditions use it.

_TOKEN = re.compile(r"\s*(?:(?P<str>'(?:[^']|'')*')|(?P<num>\d+(?:\.\d+)?)|(?P<op>&&|\|\||==|!=|<=|>=|[<>!(),])"
                    r"|(?P<id>[A-Za-z_][\w-]*(?:\.(?:\*|[A-Za-z_][\w-]*))*))")


def _tokens(expr):
    pos, out = 0, []
    expr = expr.strip()
    while pos < len(expr):
        m = _TOKEN.match(expr, pos)
        if not m or m.end() == pos:
            raise ValueError(f"cannot read the expression at {expr[pos:]!r}")
        pos = m.end()
        kind = m.lastgroup
        tok = m.group(kind)
        if kind == "str":
            out.append(("lit", tok[1:-1].replace("''", "'")))
        elif kind == "num":
            out.append(("lit", float(tok)))
        elif kind == "id" and tok in ("true", "false", "null"):
            out.append(("lit", {"true": True, "false": False, "null": _NULL}[tok]))
        else:
            out.append((kind, tok))
    return out


def _truthy(v):
    if v is UNKNOWN:
        return UNKNOWN
    return not (v is _NULL or v is False or v == "" or v == 0)


def _not(v):
    t = _truthy(v)
    return UNKNOWN if t is UNKNOWN else not t


def _and(a, b):
    ta, tb = _truthy(a), _truthy(b)
    if ta is False or tb is False:
        return False
    return UNKNOWN if UNKNOWN in (ta, tb) else True


def _or(a, b):
    ta, tb = _truthy(a), _truthy(b)
    if ta is True or tb is True:
        return True
    return UNKNOWN if UNKNOWN in (ta, tb) else False


def _eq(a, b):
    if a is UNKNOWN or b is UNKNOWN:
        return UNKNOWN
    if isinstance(a, str) and isinstance(b, str):
        return a.lower() == b.lower()  # GitHub compares strings ignoring case.
    return a == b


def _call(name, args):
    name = name.lower()
    if name in ("always", "success"):
        return True  # A job's condition is read for a run whose needs succeeded.
    if name in ("cancelled", "failure"):
        return False
    if UNKNOWN in args:
        return UNKNOWN
    if name == "contains":
        hay, needle = args
        return needle.lower() in hay.lower() if isinstance(hay, str) else needle in hay
    if name == "startswith":
        return args[0].lower().startswith(args[1].lower())
    if name == "endswith":
        return args[0].lower().endswith(args[1].lower())
    return UNKNOWN


def _lookup(name, ctx):
    if name == "github.event_name":
        return ctx["event"]
    if name == "github.ref":
        return f"refs/heads/{ctx['ref']}" if ctx.get("ref", "*") != "*" else UNKNOWN
    if name == "github.event.pull_request.base.ref":
        if ctx["event"] != "pull_request":
            return _NULL
        return ctx["base"] if ctx["base"] != "*" else UNKNOWN
    if name == "github.base_ref":
        return ctx["base"] if ctx["event"] == "pull_request" and ctx["base"] != "*" else (
            UNKNOWN if ctx["event"] == "pull_request" else "")
    return UNKNOWN


def evaluate(expr, ctx):
    """True, False or None (unknown) for a condition in a context."""
    if not expr.strip():
        return True
    toks = _tokens(expr)
    pos = 0

    def peek():
        return toks[pos] if pos < len(toks) else (None, None)

    def take(kind=None, value=None):
        nonlocal pos
        tok = peek()
        if (kind and tok[0] != kind) or (value and tok[1] != value):
            raise ValueError(f"expected {value or kind} in {expr!r}")
        pos += 1
        return tok

    def primary():
        kind, tok = peek()
        if kind == "op" and tok == "!":
            take()
            return _not(primary())
        if kind == "op" and tok == "(":
            take()
            v = disjunction()
            take("op", ")")
            return v
        if kind == "lit":
            take()
            return tok
        if kind == "id":
            take()
            if peek() == ("op", "("):
                take()
                args = []
                while peek() != ("op", ")"):
                    args.append(disjunction())
                    if peek() == ("op", ","):
                        take()
                take("op", ")")
                return _call(tok, args)
            return _lookup(tok, ctx)
        raise ValueError(f"cannot read {expr!r}")

    def comparison():
        v = primary()
        while peek() in (("op", "=="), ("op", "!=")):
            op = take()[1]
            w = primary()
            v = _eq(v, w) if op == "==" else _not(_eq(v, w))
        return v

    def conjunction():
        v = comparison()
        while peek() == ("op", "&&"):
            take()
            v = _and(v, comparison())
        return v

    def disjunction():
        v = conjunction()
        while peek() == ("op", "||"):
            take()
            v = _or(v, conjunction())
        return v

    v = disjunction()
    if pos != len(toks):
        raise ValueError(f"cannot read the end of {expr!r}")
    return _truthy(v)


def _all_and(a, b):
    """Both must hold: True only if both are, False if either is."""
    if a is False or b is False:
        return False
    return UNKNOWN if UNKNOWN in (a, b) else True


def job_runs(workflows, jobs_of):
    """Every (workflow, job id, job text, context, sure) in which a job runs,
    `sure` being True (surely runs) or None (may run). `workflows` maps a
    workflow's path to its text; `jobs_of(text)` gives `{job id: job text}`.
    A called workflow runs in each context its caller's job runs in."""
    contexts = {}  # workflow path -> [(ctx, sure)]

    def of(path, seen=()):
        if path in contexts:
            return contexts[path]
        if path in seen:
            raise ValueError(f"a cycle of workflow calls through {path}")
        found = [(ctx, True) for ctx in triggers(workflows[path])]
        for caller, text in workflows.items():
            for job in jobs_of(text).values():
                m = re.search(r"(?m)^    uses: *\./(\.github/workflows/\S+)$", job)
                if not m or m.group(1) != path:
                    continue
                for ctx, sure in of(caller, seen + (path,)):
                    runs = _all_and(sure, evaluate(job_if(job), ctx))
                    if runs is not False:
                        found.append((ctx, runs))
        contexts[path] = found
        return found

    for path, text in workflows.items():
        for name, job in jobs_of(text).items():
            for ctx, sure in of(path):
                runs = _all_and(sure, evaluate(job_if(job), ctx))
                if runs is not False:
                    yield path, name, job, ctx, runs
