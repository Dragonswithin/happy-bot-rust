// A shortcut that works in every application, for the search bar on Windows.
//
// Windows sends the key press to the thread that registered it and lets that
// program come to the front. So the app owns the shortcut and not the daemon.
// One combination belongs to one program at a time; `problem` says when
// another one has it. The registration ends with this object.
//
// While Start, Search or another panel of the taskbar is open, Windows lets no
// program come to the front. `activated` therefore waits until such a panel has
// closed, for which this object presses Escape as a person would. Windows may refuse
// a moment longer, so the window that opens then asks through `bringForward`.
#pragma once
#include <QAbstractNativeEventFilter>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QTimer>
#include <QWindow>

class GlobalShortcut : public QObject, public QAbstractNativeEventFilter {
    Q_OBJECT
    /// Such as "Ctrl+Alt+Space". Empty turns the shortcut off.
    Q_PROPERTY(QString sequence READ sequence WRITE setSequence NOTIFY changed)
    /// Why the shortcut does not work, in words for the user, or empty.
    Q_PROPERTY(QString problem READ problem NOTIFY changed)
    QString keys;
    QString reason;
    int id = 0;
    QTimer closing;  // runs while a panel is asked to close
    int looks = 0;   // how often it was looked at since
    QTimer asking;   // runs until `wanted` is in front, or half a second
    QPointer<QWindow> wanted;
    int asked = 0;

    void release();
    void lookAgain();
    void askAgain();
public:
    explicit GlobalShortcut(QObject *parent = nullptr);
    ~GlobalShortcut() override;
    QString sequence() const { return keys; }
    QString problem() const { return reason; }
    void setSequence(const QString &sequence);
    /// Why a shortcut cannot be used, or empty. One that this app already has is fine.
    Q_INVOKABLE QString check(const QString &sequence) const;
    /// The written form of a pressed key, or empty while only Ctrl, Alt, Shift or Win is held.
    Q_INVOKABLE QString written(int key, int modifiers) const;
    /// Gives the keyboard to a visible window. Qt's `active` is no proof of that: it is
    /// already true when only this program thinks so.
    Q_INVOKABLE void bringForward(QWindow *window);
    bool nativeEventFilter(const QByteArray &type, void *message, qintptr *result) override;
signals:
    void changed();
    void activated();
};
