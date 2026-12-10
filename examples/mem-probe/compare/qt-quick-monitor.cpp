// The mem-probe `monitor` scene in Qt Quick (scene.h has the scene).
//
//   qt-quick-monitor [--period MS] [--screenshot PNG]
//
// A QML Window of 1280x800 (monitor.qml, compiled into the binary as a Qt
// resource): a header Row of Texts and a 4x5 GridLayout of cards; each
// graph is a QtQuick.Shapes Shape whose PathPolylines take their points
// from this C++ backend, the way a Qt Quick monitor keeps its data in C++
// and draws in QML. The renderer is Qt's own choice (OpenGL on Linux), or
// QSG_RHI_BACKEND=vulkan, or QT_QUICK_BACKEND=software. --screenshot saves
// the window as a PNG when the history has filled (for checking the copies
// look alike; not in a measured run).
#include <QGuiApplication>
#include <QImage>
#include <QQuickWindow>
#include <QList>
#include <QObject>
#include <QPointF>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QTimer>

#include "scene.h"

static Scene scene;

class Monitor : public QObject {
    Q_OBJECT
    Q_PROPERTY(int tick READ tick NOTIFY stepped)
    Q_PROPERTY(QString clock READ clock NOTIFY stepped)
    Q_PROPERTY(QString load READ load NOTIFY stepped)
    Q_PROPERTY(QString processes READ processes NOTIFY stepped)
    Q_PROPERTY(QString inUse READ inUse NOTIFY stepped)

  public:
    int tick() const { return int(scene.tick); }
    QString clock() const { return fmt(scene_clock); }
    QString load() const { return fmt(scene_load); }
    QString processes() const { return fmt(scene_processes); }
    QString inUse() const { return fmt(scene_in_use); }

    Q_INVOKABLE QString title(int g) const {
        char b[32];
        scene_title(b, sizeof b, g);
        return QString::fromUtf8(b);
    }
    Q_INVOKABLE QString colour(int g) const { return QString::fromLatin1(SCENE_COLOURS[g % 5]); }
    // `tick` is unused: passing it makes the binding re-read on each step.
    Q_INVOKABLE QString reading(int g, int) const {
        char b[32];
        scene_reading(&scene, b, sizeof b, g);
        return QString::fromUtf8(b);
    }
    // Graph g's line in pixels of a w x h plot.
    Q_INVOKABLE QList<QPointF> line(int g, int, qreal w, qreal h) const {
        return points(g, w, h, false);
    }
    // The band under it, closed at the bottom (even graphs only).
    Q_INVOKABLE QList<QPointF> band(int g, int, qreal w, qreal h) const {
        return points(g, w, h, true);
    }

    void step() {
        if (scene_tick(&scene)) emit stepped();
    }

  signals:
    void stepped();

  private:
    static QString fmt(void (*f)(const Scene *, char *, size_t)) {
        char b[64];
        f(&scene, b, sizeof b);
        return QString::fromUtf8(b);
    }
    static QList<QPointF> points(int g, qreal w, qreal h, bool band) {
        const SceneRing &r = scene.rings[g];
        QList<QPointF> pts;
        if (!r.len) return pts;
        const qreal sx = w / (SCENE_HISTORY - 1), sy = h / SCENE_TOP;
        pts.reserve(r.len + 3);
        for (int k = 0; k < r.len; k++)
            pts.append(QPointF(scene_x(k, r.len) * sx, (SCENE_TOP - scene_point(&scene, g, k)) * sy));
        if (band) {
            pts.append(QPointF((SCENE_HISTORY - 1) * sx, h));
            pts.append(QPointF(scene_x(0, r.len) * sx, h));
            pts.append(pts.first());
        }
        return pts;
    }
};

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    QString renderer = QStringLiteral("qt-quick-");
    if (qEnvironmentVariable("QT_QUICK_BACKEND") == QLatin1String("software"))
        renderer += QStringLiteral("software");
    else if (qEnvironmentVariableIsSet("QSG_RHI_BACKEND"))
        renderer += qEnvironmentVariable("QSG_RHI_BACKEND");
    else
        renderer += QStringLiteral("default");
    QByteArray rname = renderer.toUtf8();
    scene_init(&scene, argc, argv, rname.constData());

    Monitor monitor;
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(QStringLiteral("monitor"), &monitor);
    engine.load(QUrl(QStringLiteral("qrc:/monitor.qml")));
    if (engine.rootObjects().isEmpty()) return 1;

    const char *screenshot = scene_arg(argc, argv, "--screenshot");
    auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, &monitor, &Monitor::step);
    if (screenshot && window)
        QObject::connect(&monitor, &Monitor::stepped, window, [&] {
            if (scene.tick == SCENE_HISTORY) window->grabWindow().save(QString::fromLocal8Bit(screenshot));
        });
    timer.start(int(scene.period));
    return app.exec();
}

#include "qt-quick-monitor.moc"
