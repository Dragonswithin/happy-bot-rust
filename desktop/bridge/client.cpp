// This Qt adapter can start only the Rust client's pipe interface. Rust owns
// endpoint discovery, credentials, transport, validation and activation.
#include <QPointer>
#include <QProcess>
#include <QQmlExtensionPlugin>
#include <QTimer>
#include <qqml.h>

class Request : public QObject {
    Q_OBJECT
    QPointer<QProcess> active;

public:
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
        const auto finish = [this, process, revision](bool success) {
            process->deleteLater();
            if (active != process)
                return;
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
        QTimer::singleShot(7500, process, [process] { process->kill(); });
        process->setStandardErrorFile(QProcess::nullDevice());
        process->start(qEnvironmentVariable("HAPPY_BOT_CLIENT", QStringLiteral("happy-bot")),
                       {QStringLiteral("ui-request")});
        process->write(payload.toUtf8());
        process->closeWriteChannel();
    }

signals:
    void received(int revision, const QString &payload);
};

class ClientPlugin : public QQmlExtensionPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QQmlExtensionInterface_iid)
public:
    void registerTypes(const char *uri) override {
        qmlRegisterType<Request>(uri, 1, 0, "Request");
    }
};

#include "client.moc"
