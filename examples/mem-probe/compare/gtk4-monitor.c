/* The mem-probe `monitor` scene in GTK 4 (scene.h has the scene).
 *
 *   gtk4-monitor [--period MS] [--snapshot] [--screenshot PNG]
 *
 * A GtkApplicationWindow of 1280x800 holding a header row of labels and a
 * 4x5 GtkGrid of cards; each card is a box with a title, a reading and a
 * graph. The graphs are drawn the way a GTK 4 app draws them:
 *
 * - by default a GtkDrawingArea with Cairo (what GNOME System Monitor and
 *   most GTK monitors do): GTK rasterizes each area on the CPU and, on its
 *   GPU renderers, uploads it as a texture;
 * - with --snapshot a widget that appends GskPaths to its GtkSnapshot
 *   (GTK 4.14+), which the GPU renderers draw on the GPU.
 *
 * The renderer is GTK's own choice, or GSK_RENDERER=vulkan|ngl|cairo.
 * --screenshot saves the window's content as a PNG when the history has
 * filled (for checking the copies look alike; not in a measured run). */
#include <gtk/gtk.h>

#include "scene.h"

static Scene scene;
static GtkWidget *graphs[SCENE_GRAPHS];
static GtkWidget *readings[SCENE_GRAPHS];
static GtkWidget *clock_label, *load_label, *processes_label, *in_use_label;
static gboolean use_snapshot;
static const char *screenshot;
static GtkWidget *window;
static gboolean shot_pending;

static const char *CSS =
    "window.monitor { background: #f4f5f7; color: #1d2025; font-family: sans-serif;"
    "  font-size: 12px; }"
    ".header { font-size: 13px; }"
    ".bold { font-weight: bold; }"
    ".card { background: #ffffff; border: 1px solid #dde0e4; border-radius: 6px;"
    "  padding: 6px 8px; }"
    ".title { font-weight: 600; }"
    ".reading { font-feature-settings: \"tnum\"; }";

static void colour_of(int g, GdkRGBA *rgba) {
    gdk_rgba_parse(rgba, SCENE_COLOURS[g % 5]);
}

/* ── Cairo, in a GtkDrawingArea ───────────────────────────────────────── */

static void draw_cairo(GtkDrawingArea *area, cairo_t *cr, int w, int h, gpointer data) {
    (void)area;
    int g = GPOINTER_TO_INT(data);
    double sx = w / (double)(SCENE_HISTORY - 1), sy = h / (double)SCENE_TOP;
    cairo_set_line_width(cr, 1.0);
    cairo_set_source_rgb(cr, 0xd6 / 255.0, 0xd9 / 255.0, 0xde / 255.0);
    for (int y = 25; y <= 75; y += 25) {
        double py = floor(y * sy) + 0.5;
        cairo_move_to(cr, 0, py);
        cairo_line_to(cr, w, py);
    }
    cairo_stroke(cr);
    const SceneRing *r = &scene.rings[g];
    if (!r->len) return;
    GdkRGBA c;
    colour_of(g, &c);
    for (int k = 0; k < r->len; k++) {
        double x = scene_x(k, r->len) * sx, y = (SCENE_TOP - scene_point(&scene, g, k)) * sy;
        if (k == 0)
            cairo_move_to(cr, x, y);
        else
            cairo_line_to(cr, x, y);
    }
    if (g % 2 == 0) {
        cairo_path_t *line = cairo_copy_path(cr);
        cairo_line_to(cr, (SCENE_HISTORY - 1) * sx, h);
        cairo_line_to(cr, scene_x(0, r->len) * sx, h);
        cairo_close_path(cr);
        cairo_set_source_rgba(cr, c.red, c.green, c.blue, 0.25);
        cairo_fill(cr);
        cairo_append_path(cr, line);
        cairo_path_destroy(line);
        cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    }
    cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
    cairo_set_line_width(cr, 1.5);
    gdk_cairo_set_source_rgba(cr, &c);
    cairo_stroke(cr);
}

/* ── GskPath, in a widget's snapshot ──────────────────────────────────── */

#define MON_TYPE_GRAPH (mon_graph_get_type())
G_DECLARE_FINAL_TYPE(MonGraph, mon_graph, MON, GRAPH, GtkWidget)
struct _MonGraph {
    GtkWidget parent;
    int g;
};
G_DEFINE_TYPE(MonGraph, mon_graph, GTK_TYPE_WIDGET)

static void mon_graph_snapshot(GtkWidget *widget, GtkSnapshot *snap) {
    int g = MON_GRAPH(widget)->g;
    float w = (float)gtk_widget_get_width(widget), h = (float)gtk_widget_get_height(widget);
    float sx = w / (float)(SCENE_HISTORY - 1), sy = h / SCENE_TOP;
    GdkRGBA grid = {0xd6 / 255.0f, 0xd9 / 255.0f, 0xde / 255.0f, 1.0f};
    for (int y = 25; y <= 75; y += 25)
        gtk_snapshot_append_color(snap, &grid, &GRAPHENE_RECT_INIT(0, floorf(y * sy), w, 1));
    const SceneRing *r = &scene.rings[g];
    if (!r->len) return;
    GdkRGBA c;
    colour_of(g, &c);
    GskPathBuilder *b = gsk_path_builder_new();
    for (int k = 0; k < r->len; k++) {
        float x = scene_x(k, r->len) * sx, y = (SCENE_TOP - scene_point(&scene, g, k)) * sy;
        if (k == 0)
            gsk_path_builder_move_to(b, x, y);
        else
            gsk_path_builder_line_to(b, x, y);
    }
    GskPath *line = gsk_path_builder_to_path(b);
    if (g % 2 == 0) {
        GskPathBuilder *band = gsk_path_builder_new();
        gsk_path_builder_add_path(band, line);
        gsk_path_builder_line_to(band, (SCENE_HISTORY - 1) * sx, h);
        gsk_path_builder_line_to(band, scene_x(0, r->len) * sx, h);
        gsk_path_builder_close(band);
        GskPath *fill = gsk_path_builder_free_to_path(band);
        GdkRGBA fc = c;
        fc.alpha = 0.25f;
        gtk_snapshot_append_fill(snap, fill, GSK_FILL_RULE_WINDING, &fc);
        gsk_path_unref(fill);
    }
    GskStroke *stroke = gsk_stroke_new(1.5f);
    gsk_stroke_set_line_join(stroke, GSK_LINE_JOIN_ROUND);
    if (g % 2 == 0) gsk_stroke_set_line_cap(stroke, GSK_LINE_CAP_ROUND);
    gtk_snapshot_append_stroke(snap, line, stroke, &c);
    gsk_stroke_free(stroke);
    gsk_path_unref(line);
    gsk_path_builder_unref(b);
}

static void mon_graph_class_init(MonGraphClass *klass) {
    GTK_WIDGET_CLASS(klass)->snapshot = mon_graph_snapshot;
}
static void mon_graph_init(MonGraph *self) { (void)self; }

/* ── The window ───────────────────────────────────────────────────────── */

static GtkWidget *label(const char *text, const char *css_class) {
    GtkWidget *l = gtk_label_new(text);
    if (css_class) gtk_widget_add_css_class(l, css_class);
    return l;
}

static GtkWidget *card(int g) {
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_add_css_class(box, "card");
    gtk_widget_set_hexpand(box, TRUE);
    gtk_widget_set_vexpand(box, TRUE);
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    char title[32];
    scene_title(title, sizeof title, g);
    GtkWidget *t = label(title, "title");
    gtk_widget_set_hexpand(t, TRUE);
    gtk_label_set_xalign(GTK_LABEL(t), 0.0f);
    readings[g] = label("\xe2\x80\x93", "reading");
    gtk_box_append(GTK_BOX(row), t);
    gtk_box_append(GTK_BOX(row), readings[g]);
    gtk_box_append(GTK_BOX(box), row);
    GtkWidget *plot;
    if (use_snapshot) {
        plot = g_object_new(MON_TYPE_GRAPH, NULL);
        MON_GRAPH(plot)->g = g;
    } else {
        plot = gtk_drawing_area_new();
        gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(plot), draw_cairo, GINT_TO_POINTER(g),
                                       NULL);
    }
    gtk_widget_set_hexpand(plot, TRUE);
    gtk_widget_set_vexpand(plot, TRUE);
    graphs[g] = plot;
    gtk_box_append(GTK_BOX(box), plot);
    return box;
}

/* The window's content, rendered by its own renderer, as a PNG. */
static void save_screenshot(void) {
    GtkWidget *child = gtk_window_get_child(GTK_WINDOW(window));
    GtkSnapshot *snap = gtk_snapshot_new();
    gtk_widget_snapshot_child(window, child, snap);
    GskRenderNode *node = gtk_snapshot_free_to_node(snap);
    if (!node) g_warning("nothing to screenshot");
    if (node) {
        GskRenderer *renderer = gtk_native_get_renderer(GTK_NATIVE(window));
        GdkTexture *texture = gsk_renderer_render_texture(renderer, node, NULL);
        if (!gdk_texture_save_to_png(texture, screenshot)) g_warning("cannot save %s", screenshot);
        g_object_unref(texture);
        gsk_render_node_unref(node);
    }
}

/* After a frame is painted every widget has its allocation again. */
static void after_paint(GdkFrameClock *clock, gpointer data) {
    (void)clock;
    (void)data;
    if (!shot_pending) return;
    shot_pending = FALSE;
    save_screenshot();
}

static gboolean on_tick(gpointer data) {
    (void)data;
    if (!scene_tick(&scene)) return G_SOURCE_CONTINUE;
    char buf[64];
    for (int g = 0; g < SCENE_GRAPHS; g++) {
        scene_reading(&scene, buf, sizeof buf, g);
        gtk_label_set_text(GTK_LABEL(readings[g]), buf);
        gtk_widget_queue_draw(graphs[g]);
    }
    scene_clock(&scene, buf, sizeof buf);
    gtk_label_set_text(GTK_LABEL(clock_label), buf);
    scene_load(&scene, buf, sizeof buf);
    gtk_label_set_text(GTK_LABEL(load_label), buf);
    scene_processes(&scene, buf, sizeof buf);
    gtk_label_set_text(GTK_LABEL(processes_label), buf);
    scene_in_use(&scene, buf, sizeof buf);
    gtk_label_set_text(GTK_LABEL(in_use_label), buf);
    if (screenshot && scene.tick == SCENE_HISTORY) shot_pending = TRUE;
    return G_SOURCE_CONTINUE;
}

static void activate(GtkApplication *app, gpointer data) {
    (void)data;
    GtkCssProvider *css = gtk_css_provider_new();
    gtk_css_provider_load_from_string(css, CSS);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(), GTK_STYLE_PROVIDER(css),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
    g_object_unref(css);

    GtkWidget *win = window = gtk_application_window_new(app);
    gtk_widget_add_css_class(win, "monitor");
    gtk_window_set_title(GTK_WINDOW(win), "gtk4 monitor");
    gtk_window_set_default_size(GTK_WINDOW(win), SCENE_WIDTH, SCENE_HEIGHT);

    GtkWidget *root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_margin_start(root, 8);
    gtk_widget_set_margin_end(root, 8);
    gtk_widget_set_margin_top(root, 8);
    gtk_widget_set_margin_bottom(root, 8);

    GtkWidget *header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 24);
    gtk_widget_add_css_class(header, "header");
    gtk_box_append(GTK_BOX(header), label("mem-probe monitor", "bold"));
    char buf[64];
    scene_clock(&scene, buf, sizeof buf);
    gtk_box_append(GTK_BOX(header), clock_label = label(buf, NULL));
    scene_load(&scene, buf, sizeof buf);
    gtk_box_append(GTK_BOX(header), load_label = label(buf, NULL));
    scene_processes(&scene, buf, sizeof buf);
    gtk_box_append(GTK_BOX(header), processes_label = label(buf, NULL));
    scene_in_use(&scene, buf, sizeof buf);
    gtk_box_append(GTK_BOX(header), in_use_label = label(buf, NULL));
    gtk_box_append(GTK_BOX(root), header);

    GtkWidget *grid = gtk_grid_new();
    gtk_grid_set_row_spacing(GTK_GRID(grid), 8);
    gtk_grid_set_column_spacing(GTK_GRID(grid), 8);
    gtk_grid_set_row_homogeneous(GTK_GRID(grid), TRUE);
    gtk_grid_set_column_homogeneous(GTK_GRID(grid), TRUE);
    gtk_widget_set_vexpand(grid, TRUE);
    for (int g = 0; g < SCENE_GRAPHS; g++) gtk_grid_attach(GTK_GRID(grid), card(g), g % 4, g / 4, 1, 1);
    gtk_box_append(GTK_BOX(root), grid);

    gtk_window_set_child(GTK_WINDOW(win), root);
    gtk_window_present(GTK_WINDOW(win));
    if (screenshot)
        g_signal_connect(gtk_widget_get_frame_clock(win), "after-paint", G_CALLBACK(after_paint), NULL);
    g_timeout_add(scene.period, on_tick, NULL);
}

int main(int argc, char **argv) {
    use_snapshot = scene_has_flag(argc, argv, "--snapshot");
    screenshot = scene_arg(argc, argv, "--screenshot");
    const char *r = g_getenv("GSK_RENDERER");
    char renderer[64];
    snprintf(renderer, sizeof renderer, "gtk-%s%s", r ? r : "default",
             use_snapshot ? "-snapshot" : "-cairo");
    scene_init(&scene, argc, argv, renderer);
    GtkApplication *app = gtk_application_new("org.rinch.MemProbeGtkMonitor",
                                              G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(activate), NULL);
    /* Our own options are parsed above: GApplication sees none. */
    char *args[] = {argv[0], NULL};
    int status = g_application_run(G_APPLICATION(app), 1, args);
    g_object_unref(app);
    return status;
}
