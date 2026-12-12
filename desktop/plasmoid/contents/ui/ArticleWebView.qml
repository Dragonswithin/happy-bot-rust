/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import QtWebEngine

/**
 * An offline library page as its site shows it: the archive's own page (pictures, tables, the
 * site's styles) in a web view, loaded from the daemon's loopback page server
 * (src/happy_bot/offline_pages.py). ArticleView.qml loads this file through a Loader, so where
 * QtWebEngine is missing or cannot start, it shows its text view instead.
 *
 * A video in the page plays in place, and a scanned book (a PDF) opens in the view's own PDF reader;
 * the page server sends such files in the pieces the player asks for.
 *
 * `pageUrl` is the article's address (`session.reader.article.url`, set by ArticleView.qml). Links between
 * articles stay in their archive on the page server (`base`, the part of the address up to and
 * including the secret and the archive's name)
 * and open here, also when the page asks for a new window for them (a document library's books);
 * anything else (a web address, an edit link) is refused here and opened in the user's browser
 * instead, and pages may not open windows of their own. As the user follows links,
 * `shown(title, path)` reports the article in view, so the header's title and "Ask about this"
 * follow. `back()` goes back one page and returns false when there is none, for ResultsView.qml's
 * Back button. The view uses the default off-the-record profile, so nothing
 * from it (history, cache, cookies) is written to disk; the page server's policy keeps the page
 * from contacting the internet.
 */
WebEngineView {
    id: web

    property url pageUrl
    readonly property string base: {
        const url = String(web.pageUrl);
        const match = url.match(/^(https?:\/\/[^\/]+\/[^\/]+\/[^\/]+\/)/);
        return match ? match[1] : "";
    }

    function back() {
        if (web.canGoBack) {
            web.goBack();
            return true;
        }
        return false;
    }

    signal shown(string title, string path)
    signal externalLinkRequested(string url)

    function openExternal(url) {
        const target = String(url);
        if (/^https?:\/\//i.test(target))
            web.externalLinkRequested(target);
        else
            Qt.openUrlExternally(url);
    }

    url: web.pageUrl
    settings.javascriptCanOpenWindows: false
    settings.localContentCanAccessRemoteUrls: false
    settings.focusOnNavigationEnabled: false  // typing stays in Happy Bot's field
    // A scanned book in an archive is a PDF: the view shows it with the reader built into it.
    settings.pluginsEnabled: true
    settings.pdfViewerEnabled: true

    onNavigationRequested: request => {
        const target = String(request.url);
        // The PDF reader is a page of the view's own, loaded in a frame inside the document's page.
        const reader = !request.isMainFrame && target.startsWith("chrome-extension://");
        if (web.base.length > 0 && !target.startsWith(web.base) && !target.startsWith("data:") && !reader) {
            request.reject();
            web.openExternal(request.url);
        }
    }
    onNewWindowRequested: request => {
        // A document library lists its books as links that ask for a new window: one that stays in the
        // archive opens here instead (as a navigation of the page's own, so `url` keeps following `pageUrl`).
        const target = String(request.requestedUrl);
        if (web.base.length > 0 && target.startsWith(web.base))
            web.runJavaScript("window.location.href = " + JSON.stringify(target));
        else
            web.openExternal(request.requestedUrl);
    }
    onTitleChanged: {
        const address = String(web.url);
        if (web.base.length > 0 && address.startsWith(web.base) && web.title.length > 0) {
            web.shown(web.title, decodeURIComponent(address.substring(web.base.length)));
        }
    }
}
