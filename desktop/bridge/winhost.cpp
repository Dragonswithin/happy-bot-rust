// See winhost.h. The Rust client owns starting, finding and trusting the daemon.
#include "winhost.h"
#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QImage>
#include <QPainter>
#include <QProcess>
#include <QSettings>
#include <QStandardPaths>
#include <QUrl>
#include <QWinEventNotifier>
#include <objbase.h>
#include <shobjidl.h>
#include <algorithm>

namespace winhost {
void startSession() {
    const auto variable = "HAPPY_BOT_CLIENT";
    if (!qEnvironmentVariableIsSet(variable)) {
        const QFileInfo client(QCoreApplication::applicationDirPath() + QStringLiteral("/../bin/happy-bot.exe"));
        if (client.isFile())
            qputenv(variable, QDir::toNativeSeparators(client.canonicalFilePath()).toUtf8());
    }
    QProcess client;
    client.setStandardOutputFile(QProcess::nullDevice());
    client.setStandardErrorFile(QProcess::nullDevice());
    client.start(qEnvironmentVariable(variable, QStringLiteral("happy-bot")), {QStringLiteral("start")});
    client.waitForFinished(20000);
}

void joinDesktop() {
    SetCurrentProcessExplicitAppUserModelID(L"HappyBot.Assistant");
    // `end` in crates/platform/src/windows/app.rs sets it. Windows closes it with the app.
    if (const HANDLE asked = CreateEventW(nullptr, FALSE, FALSE, L"Local\\HappyBot.Quit")) {
        auto *notifier = new QWinEventNotifier(asked, qApp);
        QObject::connect(notifier, &QWinEventNotifier::activated, qApp, &QCoreApplication::quit);
    }
}

QString lockFile() {
    // The daemon created this folder for this user alone, and finds it by the same variable.
    const QFileInfo local(qEnvironmentVariable("LOCALAPPDATA"));
    return (local.isAbsolute() ? QDir::fromNativeSeparators(local.filePath())
                               : QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation))
        + QStringLiteral("/Happy Bot/Session/app.lock");
}

void useIcons(const QString &contents) {
    // One variant serves light and dark: the app paints icons of one color itself.
    QIcon::setThemeSearchPaths({contents + QStringLiteral("icons")});
    QIcon::setThemeName(QStringLiteral("breeze"));
}

QIcon onTaskbar(const QIcon &icon) {
    // Windows has a setting of its own for the taskbar, apart from the one for apps.
    const QSettings personal(QStringLiteral("HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion"
                                            "\\Themes\\Personalize"), QSettings::NativeFormat);
    const QColor ink = personal.value(QStringLiteral("SystemUsesLightTheme"), 1).toInt() ? Qt::black : Qt::white;
    QIcon painted;
    for (const int size : {16, 20, 24, 32, 48}) {
        auto image = icon.pixmap(QSize(size, size), 1.0).toImage().convertToFormat(QImage::Format_ARGB32_Premultiplied);
        QPainter painter(&image);
        painter.setCompositionMode(QPainter::CompositionMode_SourceIn);
        painter.fillRect(image.rect(), ink);
        painter.end();
        painted.addPixmap(QPixmap::fromImage(image));
    }
    return painted;
}

namespace {
// QImage::fromHBITMAP would leave out how transparent each point is.
QImage read(HBITMAP picture) {
    BITMAP about{};
    if (!GetObjectW(picture, sizeof(about), &about) || about.bmWidth <= 0 || about.bmHeight <= 0) return {};
    QImage image(about.bmWidth, about.bmHeight, QImage::Format_ARGB32_Premultiplied);
    BITMAPINFO wanted{};
    wanted.bmiHeader.biSize = sizeof(wanted.bmiHeader);
    wanted.bmiHeader.biWidth = about.bmWidth;
    wanted.bmiHeader.biHeight = -about.bmHeight;  // from the top down, as in QImage
    wanted.bmiHeader.biPlanes = 1;
    wanted.bmiHeader.biBitCount = 32;
    wanted.bmiHeader.biCompression = BI_RGB;
    const HDC screen = GetDC(nullptr);
    const int rows = GetDIBits(screen, picture, 0, UINT(about.bmHeight), image.bits(), &wanted, DIB_RGB_COLORS);
    ReleaseDC(nullptr, screen);
    if (rows != about.bmHeight) return {};
    // Pictures of fewer colors come without transparency, which reads as invisible.
    const auto *points = reinterpret_cast<const QRgb *>(image.constBits());
    const bool visible = std::any_of(points, points + qsizetype(about.bmWidth) * about.bmHeight,
                                     [](QRgb point) { return qAlpha(point) != 0; });
    return visible ? image : image.convertToFormat(QImage::Format_RGB32);
}
}

QImage ShellIcons::requestImage(const QString &escaped, QSize *size, const QSize &wanted) {
    // Qt leaves the backslashes and braces as the page had to write them, such as %5C.
    const auto address = QUrl::fromPercentEncoding(escaped.toUtf8());
    QImage image;
    const int side = qBound(16, qMax(wanted.width(), wanted.height()), 256);
    if (address.startsWith(QStringLiteral("shell:AppsFolder\\"))) {
        const auto entered = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        IShellItemImageFactory *item = nullptr;
        if (SUCCEEDED(SHCreateItemFromParsingName(reinterpret_cast<const wchar_t *>(address.utf16()), nullptr,
                                                  IID_PPV_ARGS(&item)))) {
            HBITMAP picture = nullptr;
            if (SUCCEEDED(item->GetImage({side, side}, SIIGBF_ICONONLY, &picture))) {
                image = read(picture);
                DeleteObject(picture);
            }
            item->Release();
        }
        if (SUCCEEDED(entered)) CoUninitialize();
    }
    if (size) *size = image.size();
    return image;
}
}
