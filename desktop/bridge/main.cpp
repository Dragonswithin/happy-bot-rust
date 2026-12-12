// Give the shared window its own desktop identity on Wayland. Search and
// session access use the same bridge as the Plasma applet.
#include <QApplication>
#include <QFileInfo>
#include <QDir>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QUrl>
#include <algorithm>

int main(int argc, char **argv) {
    qputenv("QT_QPA_PLATFORM", "wayland");
    QCoreApplication::setApplicationName(QStringLiteral("happy-bot"));
    QGuiApplication::setDesktopFileName(QStringLiteral("io.github.dragonswithin.happybot.rust"));
    QApplication app(argc, argv);
    QGuiApplication::setApplicationDisplayName(QStringLiteral("Happy Bot"));
    QQmlApplicationEngine engine;
    const auto contents = app.applicationDirPath() + QStringLiteral(
        "/../share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents/");
    const auto desktop = qEnvironmentVariable("XDG_CURRENT_DESKTOP").toUpper().split(':');
    const bool plasma = desktop.contains(QStringLiteral("KDE"))
        && !qEnvironmentVariableIsSet("HAPPY_BOT_PORTABLE");
    if (!plasma) {
        // Minimal Wayland sessions may not set an icon theme. Keep an existing
        // desktop theme and fill missing actions from a freedesktop theme.
        const auto paths = QIcon::themeSearchPaths();
        for (const QString &fallback : {QStringLiteral("breeze"), QStringLiteral("Adwaita")}) {
            const auto available = std::any_of(paths.cbegin(), paths.cend(), [&](const QString &path) {
                return QFileInfo::exists(QDir(path).filePath(fallback + QStringLiteral("/index.theme")));
            });
            if (available) {
                QIcon::setFallbackThemeName(fallback);
                if (QIcon::themeName().isEmpty() || QIcon::themeName() == QStringLiteral("hicolor"))
                    QIcon::setThemeName(fallback);
                break;
            }
        }
    }
    const auto file = contents + (plasma ? QStringLiteral("ui/App.qml")
                                        : QStringLiteral("portable/App.qml"));
    // Qt 6.4 derives the plugin URI from the path below an import root.
    engine.addImportPath(QFileInfo(file).absolutePath());
    engine.load(QUrl::fromLocalFile(file));
    if (engine.rootObjects().isEmpty())
        return 1;
    return app.exec();
}
