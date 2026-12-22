// See shortcut.h.
#include "shortcut.h"
#include <QCoreApplication>
#include <QKeySequence>
#include <QStringList>
#include <windows.h>

namespace {
struct Keys {
    UINT modifiers = 0;
    UINT key = 0;
    QString problem;
};

UINT virtualKey(Qt::Key key) {
    if ((key >= Qt::Key_A && key <= Qt::Key_Z) || (key >= Qt::Key_0 && key <= Qt::Key_9))
        return UINT(key);  // Windows uses the same numbers
    if (key >= Qt::Key_F1 && key <= Qt::Key_F24)
        return VK_F1 + UINT(key - Qt::Key_F1);
    switch (key) {
    case Qt::Key_Space: return VK_SPACE;
    case Qt::Key_Insert: return VK_INSERT;
    case Qt::Key_Home: return VK_HOME;
    case Qt::Key_End: return VK_END;
    case Qt::Key_PageUp: return VK_PRIOR;
    case Qt::Key_PageDown: return VK_NEXT;
    default: return 0;
    }
}

Keys read(const QString &sequence) {
    Keys keys;
    const auto parsed = QKeySequence::fromString(sequence, QKeySequence::PortableText);
    if (parsed.count() != 1) {
        keys.problem = GlobalShortcut::tr("Type one combination, such as Ctrl+Alt+Space.");
        return keys;
    }
    const auto held = parsed[0].keyboardModifiers();
    if (held & Qt::ControlModifier) keys.modifiers |= MOD_CONTROL;
    if (held & Qt::AltModifier) keys.modifiers |= MOD_ALT;
    if (held & Qt::ShiftModifier) keys.modifiers |= MOD_SHIFT;
    if (held & Qt::MetaModifier) keys.modifiers |= MOD_WIN;
    keys.key = virtualKey(parsed[0].key());
    // One key alone, or with Shift, is needed for typing everywhere else.
    if (!keys.key || !(keys.modifiers & ~UINT(MOD_SHIFT)))
        keys.problem = GlobalShortcut::tr("Use Ctrl, Alt or Win together with a letter, a digit, a function key or Space.");
    return keys;
}

QString taken(const QString &sequence) {
    return GlobalShortcut::tr("Another program or Windows itself uses %1. Choose another shortcut.").arg(sequence);
}

// Numbers for this process only. Windows reserves those from 0xC000 for libraries.
int nextId = 1;
QStringList held;  // the working shortcuts of this process
}

GlobalShortcut::GlobalShortcut(QObject *parent) : QObject(parent) {
    qApp->installNativeEventFilter(this);
}

GlobalShortcut::~GlobalShortcut() {
    release();
    if (qApp) qApp->removeNativeEventFilter(this);
}

void GlobalShortcut::release() {
    if (id) {
        UnregisterHotKey(nullptr, id);
        held.removeOne(keys);
    }
    id = 0;
}

void GlobalShortcut::setSequence(const QString &sequence) {
    if (sequence == keys && (id || sequence.isEmpty())) return;
    release();
    keys = sequence;
    reason.clear();
    if (!sequence.isEmpty()) {
        const auto wanted = read(sequence);
        reason = wanted.problem;
        if (reason.isEmpty()) {
            if (RegisterHotKey(nullptr, nextId, wanted.modifiers | MOD_NOREPEAT, wanted.key)) {
                id = nextId++;
                held.append(sequence);
            } else {
                reason = taken(sequence);
            }
        }
    }
    emit changed();
}

QString GlobalShortcut::check(const QString &sequence) const {
    const auto wanted = read(sequence);
    if (!wanted.problem.isEmpty()) return wanted.problem;
    if (held.contains(sequence)) return {};
    const int probe = nextId++;
    if (!RegisterHotKey(nullptr, probe, wanted.modifiers, wanted.key)) return taken(sequence);
    UnregisterHotKey(nullptr, probe);
    return {};
}

QString GlobalShortcut::written(int key, int modifiers) const {
    if (key == Qt::Key_Control || key == Qt::Key_Alt || key == Qt::Key_AltGr || key == Qt::Key_Shift
        || key == Qt::Key_Meta || key == Qt::Key_unknown || !key)
        return {};
    const auto held = Qt::KeyboardModifiers::fromInt(modifiers)
        & (Qt::ControlModifier | Qt::AltModifier | Qt::ShiftModifier | Qt::MetaModifier);
    return QKeySequence(QKeyCombination(held, Qt::Key(key))).toString(QKeySequence::PortableText);
}

bool GlobalShortcut::nativeEventFilter(const QByteArray &, void *message, qintptr *) {
    const auto *event = static_cast<MSG *>(message);
    if (!id || event->message != WM_HOTKEY || event->hwnd || int(event->wParam) != id) return false;
    emit activated();
    return true;
}
