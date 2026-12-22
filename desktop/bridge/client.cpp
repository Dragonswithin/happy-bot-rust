// This Qt adapter can start only the Rust client's pipe interface. Rust owns
// endpoint discovery, credentials, transport, validation and activation.
#include <QClipboard>
#include <QColor>
#include <QDir>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QGuiApplication>
#include <QHash>
#include <QIcon>
#include <QImage>
#include <QMimeDatabase>
#include <QPointer>
#include <QProcess>
#include <QQmlExtensionPlugin>
#include <QTimer>
#include <QStandardPaths>
#include <QUrl>
#include <QWindow>
#include <qqml.h>
#ifdef Q_OS_LINUX
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#endif
#ifdef HAPPY_BOT_KWAYLAND
#include <KWayland/Client/surface.h>
#endif
#ifdef Q_OS_WIN
#include "shortcut.h"
#include <windows.h>
#endif

class Request : public QObject {
    Q_OBJECT
    QPointer<QProcess> active;
    QByteArray buffered;
    bool terminal = false;

    void readEvents(QProcess *process, int revision) {
        if (active != process)
            return;
        buffered += process->readAllStandardOutput();
        qsizetype end;
        while (active == process && (end = buffered.indexOf('\n')) >= 0) {
            const auto line = buffered.left(end);
            buffered.remove(0, end + 1);
            const auto event = QJsonDocument::fromJson(line).object();
            const auto kind = event.value(QStringLiteral("type")).toString();
            if (kind.isEmpty()) {
                process->kill();
                return;
            }
            terminal = kind == QStringLiteral("done") || kind == QStringLiteral("error");
            emit fragment(revision, QString::fromUtf8(line));
        }
        if (buffered.size() > 8 * 1024 * 1024)
            process->kill();
    }

public:
    ~Request() override {
        active.clear();
        for (QProcess *child : findChildren<QProcess *>(Qt::FindDirectChildrenOnly)) {
            child->disconnect(this);
            if (child->state() != QProcess::NotRunning) {
                child->kill();
                child->waitForFinished(250);
            }
        }
    }

    Q_INVOKABLE void cancel() {
        if (auto *old = active.data()) {
            active.clear();
            old->kill();
        }
    }

    Q_INVOKABLE void send(int revision, const QString &payload) {
        cancel();
        auto *process = new QProcess(this);
        active = process;
        const auto input = QJsonDocument::fromJson(payload.toUtf8()).object();
        const auto operation = input.value(QStringLiteral("operation")).toString();
#ifdef Q_OS_WIN
        // The daemon opens files and applications from the background. Only the program
        // in front may let their windows come forward. This ends with the next input.
        if (QGuiApplication::focusWindow() && input.value(QStringLiteral("method")) == QStringLiteral("POST"))
            AllowSetForegroundWindow(ASFW_ANY);
#endif
        const bool streaming = operation == QStringLiteral("ask");
        if (streaming) {
            terminal = false;
            buffered.clear();
            connect(process, &QProcess::readyReadStandardOutput, this,
                [this, process, revision]() { readEvents(process, revision); });
        }
        const auto finish = [this, process, revision, streaming](bool success) {
            process->deleteLater();
            if (active != process)
                return;
            if (streaming) {
                readEvents(process, revision);
                if (active == process) {
                    active.clear();
                    emit received(revision, terminal
                        ? QStringLiteral(R"({"ok":true})")
                        : QStringLiteral(R"({"ok":false,"error":"The reply was interrupted."})"));
                }
                return;
            }
            active.clear();
            const auto output = process->readAllStandardOutput();
            emit received(revision, success && !output.isEmpty()
                ? QString::fromUtf8(output)
                : QStringLiteral(R"({"ok":false,"error":"Could not reach the Happy Bot client."})"));
        };
        connect(process, &QProcess::finished, this,
            [finish](int code, QProcess::ExitStatus status) {
                finish(code == 0 && status == QProcess::NormalExit);
            });
        connect(process, &QProcess::errorOccurred, this, [finish](QProcess::ProcessError error) {
            if (error == QProcess::FailedToStart)
                finish(false);
        });
        if (!streaming)
            QTimer::singleShot(operation == QStringLiteral("request") ? 335000 : 7500, process, [process] { process->kill(); });
        process->setStandardErrorFile(QProcess::nullDevice());
        process->start(qEnvironmentVariable("HAPPY_BOT_CLIENT", QStringLiteral("happy-bot")),
                       {QStringLiteral("ui-request")});
        process->write(payload.toUtf8());
        process->closeWriteChannel();
    }

signals:
    void fragment(int revision, const QString &payload);
    void received(int revision, const QString &payload);
};

// Only presentation uses these Qt desktop conventions. Never inspect file
// contents, resolve links or hand result paths to an icon loader.
class Presentation : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString home READ home CONSTANT)
    QMimeDatabase types;
public:
    QString home() const { return QDir::toNativeSeparators(QDir::homePath()); }
    Q_INVOKABLE void commitLayer(QWindow *window) const {
        if (!window || !window->isVisible())
            return;
#ifdef HAPPY_BOT_KWAYLAND
        using KWayland::Client::Surface;
        if (auto *surface = Surface::fromWindow(window)) {
            surface->commit(Surface::CommitFlag::None);
            return;
        }
#endif
        window->requestUpdate();
    }
    Q_INVOKABLE QString fileIcon(const QString &name) const {
        return types.mimeTypeForFile(name, QMimeDatabase::MatchExtension).iconName();
    }
    Q_INVOKABLE void copyText(const QString &text) const {
        if (auto *clipboard = QGuiApplication::clipboard())
            clipboard->setText(text);
    }
};

// The shared side of the lock that daemon turns hold too. The installer takes the
// exclusive side. Only the open file matters, and closing it gives the lock back.
#ifdef Q_OS_WIN
class UpdateLock {
    Q_DISABLE_COPY(UpdateLock)
    HANDLE file = INVALID_HANDLE_VALUE;
    bool held = false;
public:
    UpdateLock() = default;
    ~UpdateLock() { close(); }
    static QString folder() {
        const QString local = qEnvironmentVariable("LOCALAPPDATA");
        return local.isEmpty() ? local : local + QStringLiteral("/Happy Bot");
    }
    bool isOpen() const { return file != INVALID_HANDLE_VALUE; }
    bool open(const QString &path) {
        // The folder is private to the user, and so is every new file in it. A link is opened itself.
        file = CreateFileW(reinterpret_cast<const wchar_t *>(QDir::toNativeSeparators(path).utf16()),
                           GENERIC_READ | FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                           nullptr, OPEN_ALWAYS, FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
        return isOpen();
    }
    bool take() {
        // Windows counts repeated locks. The daemon locks the same range: everything.
        OVERLAPPED start = {};
        return held = held || LockFileEx(file, LOCKFILE_FAIL_IMMEDIATELY, 0, MAXDWORD, MAXDWORD, &start);
    }
    void close() {
        if (isOpen()) CloseHandle(file);
        file = INVALID_HANDLE_VALUE;
        held = false;
    }
};
#else
class UpdateLock {
    QFile file;
public:
    static QString folder() { return qEnvironmentVariable("XDG_RUNTIME_DIR"); }
    bool isOpen() const { return file.isOpen(); }
    bool open(const QString &path) {
        const int fd = ::open(QFile::encodeName(path).constData(),
                              O_CLOEXEC | O_NOFOLLOW | O_WRONLY | O_CREAT | O_APPEND, 0600);
        if (fd >= 0 && file.open(fd, QIODevice::Append, QFileDevice::AutoCloseHandle)) return true;
        if (fd >= 0) ::close(fd);
        return false;
    }
    bool take() { return ::flock(file.handle(), LOCK_SH | LOCK_NB) == 0; }
    void close() { file.close(); }
};
#endif

// Keeps an update away while the UI has unfinished work. No draft data leaves the UI.
class UpdateGuard : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool needed READ needed WRITE setNeeded NOTIFY neededChanged)
    Q_PROPERTY(bool blocked READ blocked NOTIFY blockedChanged)
    UpdateLock lock;
    QTimer retry;
    bool requested = false;

    void refresh() {
        if (!requested && !blocked()) {
            lock.close();
            return;
        }
        if (!lock.isOpen()) {
            const QString dir = UpdateLock::folder();
            if (!QDir::isAbsolutePath(dir))
                return;
            if (!lock.open(dir + QStringLiteral("/happy-bot-rust-update.lock"))) {
                qWarning("Could not open the Happy Bot update lock");
                return;
            }
        }
        const bool wasBlocked = blocked();
        if (lock.take()) {
            retry.stop();
            if (!requested) lock.close();
        } else {
            // A switch is already under way. Keep a newly opened composer
            // disabled until the new daemon or the restored one is ready.
            retry.start(250);
        }
        if (blocked() != wasBlocked) emit blockedChanged();
    }
public:
    UpdateGuard() { connect(&retry, &QTimer::timeout, this, &UpdateGuard::refresh); }
    bool needed() const { return requested; }
    bool blocked() const { return retry.isActive(); }
    void setNeeded(bool value) {
        if (requested == value) return;
        requested = value;
        refresh();
        emit neededChanged();
    }
signals:
    void neededChanged();
    void blockedChanged();
};

class Locations : public QObject {
    Q_OBJECT
    Q_PROPERTY(QUrl home READ home CONSTANT)
    Q_PROPERTY(QUrl pictures READ pictures CONSTANT)
    Q_PROPERTY(QUrl documents READ documents CONSTANT)
    Q_PROPERTY(QUrl data READ data CONSTANT)
    static QUrl location(QStandardPaths::StandardLocation type) {
        return QUrl::fromLocalFile(QStandardPaths::writableLocation(type));
    }
public:
    QUrl home() const { return location(QStandardPaths::HomeLocation); }
    QUrl pictures() const { return location(QStandardPaths::PicturesLocation); }
    QUrl documents() const { return location(QStandardPaths::DocumentsLocation); }
    QUrl data() const { return location(QStandardPaths::GenericDataLocation); }
};

// Icons follow the text color of the look. Plasma's icon item does that for icons
// of one color and leaves colored ones alone. Qt's own controls paint over both,
// which turns a colored icon into a block, so the portable build asks here first.
class Icons : public QObject {
    Q_OBJECT
    QHash<QString, bool> judged;

    static bool oneColor(const QString &name, int size) {
        const auto image = QIcon::fromTheme(name).pixmap(QSize(size, size), qApp->devicePixelRatio())
            .toImage().convertToFormat(QImage::Format_ARGB32);
        int inked = 0, colored = 0, darkest = 255, lightest = 0;
        for (int y = 0; y < image.height(); ++y) {
            const auto *line = reinterpret_cast<const QRgb *>(image.constScanLine(y));
            for (int x = 0; x < image.width(); ++x) {
                if (qAlpha(line[x]) < 200) continue;  // soft edges say nothing about the ink
                ++inked;
                if (QColor(line[x]).hsvSaturation() > 84) ++colored;
                darkest = qMin(darkest, qGray(line[x]));
                lightest = qMax(lightest, qGray(line[x]));
            }
        }
        // One ink would also hide the shades of a gray picture.
        return colored * 10 <= inked * 3 && lightest - darkest <= 64;
    }
public:
    /// Whether an icon of the theme may be painted in the color of the text. A name
    /// that is empty stands for the app's own drawing, which always may.
    Q_INVOKABLE bool plain(const QString &name, qreal size) {
        if (name.isEmpty() || size < 1) return true;
        const auto key = QStringLiteral("%1/%2/%3").arg(QIcon::themeName(), name).arg(qRound(size));
        auto known = judged.constFind(key);
        if (known == judged.constEnd()) known = judged.insert(key, oneColor(name, qRound(size)));
        return *known;
    }
};

class ClientPlugin : public QQmlExtensionPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QQmlExtensionInterface_iid)
public:
    void registerTypes(const char *uri) override {
        qmlRegisterType<Request>(uri, 1, 0, "Request");
        qmlRegisterType<UpdateGuard>(uri, 1, 0, "UpdateGuard");
        qmlRegisterSingletonType<Locations>(uri, 1, 0, "Locations",
            [](QQmlEngine *, QJSEngine *) -> QObject * { return new Locations; });
        qmlRegisterSingletonType<Icons>(uri, 1, 0, "Icons",
            [](QQmlEngine *, QJSEngine *) -> QObject * { return new Icons; });
        qmlRegisterType<Presentation>(uri, 1, 0, "Presentation");
#ifdef Q_OS_WIN
        qmlRegisterType<GlobalShortcut>(uri, 1, 0, "GlobalShortcut");
#endif
    }
};

#include "client.moc"
