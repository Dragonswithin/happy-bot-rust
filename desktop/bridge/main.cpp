// Give the shared window its own desktop identity on Wayland. Search and
// session access use the same bridge as the Plasma applet.
#include <QApplication>
#include <QFileInfo>
#include <QQmlApplicationEngine>
#include <QUrl>

int main(int argc, char **argv) {
    qputenv("QT_QPA_PLATFORM", "wayland");
    QCoreApplication::setApplicationName(QStringLiteral("happy-bot"));
    QGuiApplication::setDesktopFileName(QStringLiteral("io.github.dragonswithin.happybot.rust"));
    QApplication app(argc, argv);
    QGuiApplication::setApplicationDisplayName(QStringLiteral("Happy Bot Search"));
    QQmlApplicationEngine engine;
    const auto file = app.applicationDirPath() + QStringLiteral(
        "/../share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents/ui/App.qml");
    // Qt 6.4 derives the plugin URI from the path below an import root.
    engine.addImportPath(QFileInfo(file).absolutePath());
    engine.load(QUrl::fromLocalFile(file));
    if (engine.rootObjects().isEmpty())
        return 1;
    return app.exec();
}
