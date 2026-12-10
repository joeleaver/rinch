// The mem-probe `monitor` scene in Qt Widgets (scene.h has the scene).
//
//   qt-widgets-monitor [--period MS] [--screenshot PNG]
//
// A QWidget window of 1280x800: a header row of QLabels and a 4x5
// QGridLayout of cards. A card paints its rounded box itself and holds a
// title, a reading (QLabels) and a graph widget that paints its line with
// QPainter and a QPainterPath, as a Qt Widgets monitor does (KSysGuard's
// plotter did). Qt Widgets paints on the CPU into its backing store
// (wl_shm on Wayland); it has no GPU renderer of its own. --screenshot
// saves the window as a PNG when the history has filled (for checking the
// copies look alike; not in a measured run).
#include <QApplication>
#include <QFont>
#include <QGridLayout>
#include <QHBoxLayout>
#include <QLabel>
#include <QPainter>
#include <QPainterPath>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>

#include "scene.h"

static Scene scene;

class Graph : public QWidget {
  public:
    explicit Graph(int g) : g_(g), colour_(SCENE_COLOURS[g % 5]) {
        setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
        setMinimumSize(1, 1);
    }

  protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing);
        const double w = width(), h = height();
        const double sx = w / (SCENE_HISTORY - 1), sy = h / SCENE_TOP;
        p.setPen(QPen(QColor(0xd6, 0xd9, 0xde), 1.0));
        for (int y = 25; y <= 75; y += 25) {
            const double py = std::floor(y * sy) + 0.5;
            p.drawLine(QPointF(0, py), QPointF(w, py));
        }
        const SceneRing &r = scene.rings[g_];
        if (!r.len) return;
        QPainterPath line;
        for (int k = 0; k < r.len; k++) {
            const QPointF pt(scene_x(k, r.len) * sx, (SCENE_TOP - scene_point(&scene, g_, k)) * sy);
            if (k == 0)
                line.moveTo(pt);
            else
                line.lineTo(pt);
        }
        if (g_ % 2 == 0) {
            QPainterPath band = line;
            band.lineTo((SCENE_HISTORY - 1) * sx, h);
            band.lineTo(scene_x(0, r.len) * sx, h);
            band.closeSubpath();
            QColor fill = colour_;
            fill.setAlphaF(0.25f);
            p.fillPath(band, fill);
        }
        QPen pen(colour_, 1.5);
        pen.setJoinStyle(Qt::RoundJoin);
        pen.setCapStyle(g_ % 2 == 0 ? Qt::RoundCap : Qt::FlatCap);
        p.strokePath(line, pen);
    }

  private:
    int g_;
    QColor colour_;
};

class Card : public QWidget {
  public:
    explicit Card(int g) {
        auto *col = new QVBoxLayout(this);
        col->setContentsMargins(8, 6, 8, 6);
        col->setSpacing(4);
        auto *row = new QHBoxLayout;
        char title[32];
        scene_title(title, sizeof title, g);
        auto *t = new QLabel(QString::fromUtf8(title));
        QFont tf = t->font();
        tf.setWeight(QFont::DemiBold);
        t->setFont(tf);
        reading = new QLabel(QString::fromUtf8("\xe2\x80\x93"));
        QFont rf = reading->font();
        rf.setFeature("tnum", 1);
        reading->setFont(rf);
        row->addWidget(t, 1);
        row->addWidget(reading);
        col->addLayout(row);
        graph = new Graph(g);
        col->addWidget(graph, 1);
    }
    QLabel *reading;
    Graph *graph;

  protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing);
        p.setPen(QPen(QColor(0xdd, 0xe0, 0xe4), 1.0));
        p.setBrush(Qt::white);
        p.drawRoundedRect(QRectF(rect()).adjusted(0.5, 0.5, -0.5, -0.5), 6, 6);
    }
};

int main(int argc, char **argv) {
    scene_init(&scene, argc, argv, "qt-widgets");
    const char *screenshot = scene_arg(argc, argv, "--screenshot");
    QApplication app(argc, argv);
    QFont font(QStringLiteral("sans-serif"));
    font.setPixelSize(12);
    QApplication::setFont(font);

    QWidget win;
    win.setWindowTitle(QStringLiteral("qt-widgets monitor"));
    QPalette pal = win.palette();
    pal.setColor(QPalette::Window, QColor(0xf4, 0xf5, 0xf7));
    pal.setColor(QPalette::WindowText, QColor(0x1d, 0x20, 0x25));
    win.setPalette(pal);
    win.setAutoFillBackground(true);

    auto *root = new QVBoxLayout(&win);
    root->setContentsMargins(8, 8, 8, 8);
    root->setSpacing(8);
    auto *header = new QHBoxLayout;
    header->setSpacing(24);
    QFont hf = font;
    hf.setPixelSize(13);
    auto headerLabel = [&](const char *text, bool bold) {
        auto *l = new QLabel(QString::fromUtf8(text));
        QFont f = hf;
        f.setBold(bold);
        l->setFont(f);
        header->addWidget(l);
        return l;
    };
    char buf[64];
    headerLabel("mem-probe monitor", true);
    scene_clock(&scene, buf, sizeof buf);
    QLabel *clockLabel = headerLabel(buf, false);
    scene_load(&scene, buf, sizeof buf);
    QLabel *loadLabel = headerLabel(buf, false);
    scene_processes(&scene, buf, sizeof buf);
    QLabel *processesLabel = headerLabel(buf, false);
    scene_in_use(&scene, buf, sizeof buf);
    QLabel *inUseLabel = headerLabel(buf, false);
    header->addStretch(1);
    root->addLayout(header);

    auto *grid = new QGridLayout;
    grid->setSpacing(8);
    Card *cards[SCENE_GRAPHS];
    for (int g = 0; g < SCENE_GRAPHS; g++) {
        cards[g] = new Card(g);
        grid->addWidget(cards[g], g / 4, g % 4);
    }
    for (int c = 0; c < 4; c++) grid->setColumnStretch(c, 1);
    for (int r = 0; r < 5; r++) grid->setRowStretch(r, 1);
    root->addLayout(grid, 1);

    win.resize(SCENE_WIDTH, SCENE_HEIGHT);
    win.show();

    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, [&] {
        if (!scene_tick(&scene)) return;
        char b[64];
        for (int g = 0; g < SCENE_GRAPHS; g++) {
            scene_reading(&scene, b, sizeof b, g);
            cards[g]->reading->setText(QString::fromUtf8(b));
            cards[g]->graph->update();
        }
        scene_clock(&scene, b, sizeof b);
        clockLabel->setText(QString::fromUtf8(b));
        scene_load(&scene, b, sizeof b);
        loadLabel->setText(QString::fromUtf8(b));
        scene_processes(&scene, b, sizeof b);
        processesLabel->setText(QString::fromUtf8(b));
        scene_in_use(&scene, b, sizeof b);
        inUseLabel->setText(QString::fromUtf8(b));
        if (screenshot && scene.tick == SCENE_HISTORY) win.grab().save(QString::fromLocal8Bit(screenshot));
    });
    timer.start(int(scene.period));
    return app.exec();
}
