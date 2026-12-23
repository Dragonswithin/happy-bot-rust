// The app's own process: one window, tray icon and QML engine per user session.
// On Wayland it has its own desktop identity. On Windows (winhost.h) it also has
// the daemon started. Search and session access use the same bridge as the
// Plasma applet.
#include <QApplication>
#include <QFileInfo>
#include <QDir>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QUrl>
#include <algorithm>
#include <QLockFile>
#include <QMenu>
#include <QProcess>
#include <QStandardPaths>
#include <QSystemTrayIcon>
#include <QDateTime>
#include <QCursor>
#include <QScreen>
#ifdef Q_OS_WIN
#include "winhost.h"
#endif

// The app and the widget have independent lifetimes. The daemon owns the
// activation request and validates the requested action on every invocation.
class DesktopControl final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool hasTray READ hasTray CONSTANT)
    Q_PROPERTY(QString initial READ initial CONSTANT)
    Q_PROPERTY(qint64 launchedAt READ launchedAt CONSTANT)
    const qint64 started = QDateTime::currentMSecsSinceEpoch();
    QString requested;
    QMenu menu;
    QSystemTrayIcon tray;
public:
    explicit DesktopControl(const QString &action) : requested(action) {
        if (!hasTray()) return;
        // The original app's tray menu: its contextual actions, then Quit.
        for (const auto &item : {qMakePair(tr("Settings…"), QStringLiteral("settings")),
                                 qMakePair(tr("Setup wizard…"), QStringLiteral("setup")),
                                 qMakePair(tr("New conversation"), QStringLiteral("new")),
                                 qMakePair(tr("Send feedback…"), QStringLiteral("feedback"))}) {
            menu.addAction(item.first, this, [this, action = item.second] { emit activate(action); });
        }
        menu.addSeparator();
        menu.addAction(tr("Quit Happy Bot"), qApp, &QCoreApplication::quit);
        tray.setContextMenu(&menu);
        tray.setToolTip(tr("Happy Bot"));
        connect(&tray, &QSystemTrayIcon::activated, this, [this](auto reason) {
            if (reason == QSystemTrayIcon::Trigger) emit activate(QStringLiteral("open"));
        });
    }
    bool hasTray() const { return QSystemTrayIcon::isSystemTrayAvailable(); }
    qint64 launchedAt() const { return started; }
    QString initial() const { return requested; }
    /// The screen the user works on, without its taskbar.
    Q_INVOKABLE QRect workArea() const {
        const auto *screen = QGuiApplication::screenAt(QCursor::pos());
        return (screen ? screen : QGuiApplication::primaryScreen())->availableGeometry();
    }
    Q_INVOKABLE void icon(const QString &name, const QString &description) {
        if (!hasTray()) return;
        const QUrl path(name);
#ifdef Q_OS_WIN
        const auto image = path.isLocalFile() ? QIcon(path.toLocalFile()) : winhost::onTaskbar(QIcon::fromTheme(name));
#else
        const auto image = path.isLocalFile() ? QIcon(path.toLocalFile()) : QIcon::fromTheme(name);
#endif
        tray.setIcon(image.isNull() ? qApp->windowIcon() : image);
        tray.setToolTip(description.isEmpty() ? tr("Happy Bot") : description);
        if (!tray.icon().isNull()) tray.show();
    }
    /// A short message beside the tray icon.
    Q_INVOKABLE void tell(const QString &text) {
        if (tray.isVisible()) tray.showMessage(tr("Happy Bot"), text, tray.icon());
    }
signals:
    void activate(const QString &action);
};

int main(int argc, char **argv) {
#ifdef Q_OS_WIN
    // Windows' own style cannot be recolored. Fusion is what the controls are designed on.
    qputenv("QT_QUICK_CONTROLS_STYLE", "Fusion");
    // The style for widgets decides what SystemPalette reports, and an older one is always light.
    QApplication::setStyle(QStringLiteral("Fusion"));
#else
    qputenv("QT_QPA_PLATFORM", "wayland");
#endif
    QCoreApplication::setApplicationName(QStringLiteral("happy-bot"));
    QGuiApplication::setDesktopFileName(QStringLiteral("io.github.dragonswithin.happybot.rust"));
    QApplication app(argc, argv);
    QGuiApplication::setApplicationDisplayName(QStringLiteral("Happy Bot"));
    const auto action = app.arguments().value(1, QStringLiteral("open"));
#ifdef Q_OS_WIN
    winhost::startSession();
    QLockFile lock(winhost::lockFile());
#else
    const auto runtime = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation);
    QLockFile lock(runtime + QStringLiteral("/happy-bot-rust-ui.lock"));
#endif
    lock.setStaleLockTime(0);
    if (!lock.tryLock(50) && lock.error() == QLockFile::LockFailedError) {
        if (action == QStringLiteral("start")) return 0;
        auto client = qEnvironmentVariable("HAPPY_BOT_CLIENT", QStringLiteral("happy-bot"));
        return QProcess::execute(client, {QStringLiteral("app"), QStringLiteral("--activate"),
                                         action == QStringLiteral("window") ? QStringLiteral("open") : action});
    }
#ifdef Q_OS_WIN
    winhost::joinDesktop();
#endif
    DesktopControl controls(action);
    QQmlApplicationEngine engine;
    const auto contents = app.applicationDirPath() + QStringLiteral(
        "/../share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents/");
    const auto desktop = qEnvironmentVariable("XDG_CURRENT_DESKTOP").toUpper().split(':');
    const bool plasma = desktop.contains(QStringLiteral("KDE"))
        && !qEnvironmentVariableIsSet("HAPPY_BOT_PORTABLE");
#ifdef Q_OS_WIN
    winhost::useIcons(contents);
    engine.addImageProvider(QStringLiteral("shell"), new winhost::ShellIcons);
#else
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
#endif
    const auto file = contents + (plasma ? QStringLiteral("ui/App.qml")
                                        : QStringLiteral("portable/App.qml"));
    // Qt 6.4 derives the plugin URI from the path below an import root.
    engine.addImportPath(QFileInfo(file).absolutePath());
    app.setWindowIcon(QIcon(contents + QStringLiteral("images/happy-bot.svg")));
    auto load = [&](const QString &path) {
        engine.setInitialProperties({{QStringLiteral("controls"),
                                      QVariant::fromValue(static_cast<QObject *>(&controls))}});
        engine.load(QUrl::fromLocalFile(path));
    };
    // With the button and the tray icon, Quit is in their menus. Qt would also quit
    // when a screen disconnects, because the compositor then closes the button.
#ifdef Q_OS_WIN
    app.setQuitOnLastWindowClosed(false);
    if (action != QStringLiteral("window"))
        load(contents + QStringLiteral("portable/WindowsApp.qml"));
#endif
    if (plasma && action != QStringLiteral("window")) {
        load(contents + QStringLiteral("ui/FloatingApp.qml"));
        app.setQuitOnLastWindowClosed(engine.rootObjects().isEmpty());
    }
    if (engine.rootObjects().isEmpty()) load(file);
    if (engine.rootObjects().isEmpty() && plasma) load(contents + QStringLiteral("portable/App.qml"));
    if (engine.rootObjects().isEmpty())
        return 1;
    return app.exec();
}

#include "main.moc"
