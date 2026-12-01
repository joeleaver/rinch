#!/bin/sh
#
# Install git hooks for the rinch project.
# Run this after cloning the repository.

set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# Git's own answer, not "$REPO_ROOT/.git/hooks": in a worktree `.git` is a file,
# and all the worktrees of a repository share one hooks directory.
HOOKS_DIR="$(git -C "$SCRIPT_DIR" rev-parse --path-format=absolute --git-path hooks)"

echo "Installing git hooks..."

# Copy pre-commit hook
cp "$SCRIPT_DIR/hooks/pre-commit" "$HOOKS_DIR/pre-commit"
chmod +x "$HOOKS_DIR/pre-commit"

echo "Git hooks installed successfully!"
echo ""
echo "Installed hooks:"
echo "  - pre-commit: Runs fmt and a workspace cargo check"
