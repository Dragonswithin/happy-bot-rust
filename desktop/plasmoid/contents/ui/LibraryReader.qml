/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import "messages.js" as Messages

/**
 * The offline library page being read (an article from the local Wikipedia-style archives "Search the
 * web" also searches), for AssistantSession.qml (`reader`). ResultsView.qml shows ArticleView.qml
 * instead of the matches while `article` is set.
 *
 * `open(path, title, archive)` asks the daemon for the address of the page's own web page
 * (`GET /library/page`, which ArticleWebView.qml loads) and sets `article` to `{title, path, archive,
 * shelf, url}` with `loading` and `error`; a link to another article without an archive stays in the
 * current article's archive, and its `shelf` (the archive's name for the user) is kept. Where web pages
 * cannot be shown, `loadText` fetches the article as light Markdown instead (`GET /library/article`,
 * adding `text` and `cut`, whether it was shortened). `shown(title, path)` follows a link taken inside the
 * page, so the heading names the article in view. `close` (also leaving the finder,
 * AssistantSession.qml `stopFinding`) ends it. A reply for a page no longer shown is ignored.
 *
 * `client` is anything with `request(method, path, body, ok, fail)` (AssistantSession.qml).
 */
QtObject {
    id: reader

    required property var client
    property var article: null

    /** Shows the offline library page at `path` in the archive `archive` (a hit's location and archive; a
     *  link in another article gives no archive and stays in that article's): the address of its own page
     *  (`/library/page`), which ArticleWebView.qml loads. */
    function open(path, title, archive) {
        const wanted = decodeURIComponent(String(path || "")).replace(/ /g, "_");
        const from = reader.article || ({});
        const book = archive || from.archive || "";
        reader.article = { loading: true, title: title || wanted.replace(/_/g, " "), path: wanted, archive: book,
                            shelf: from.archive === book ? (from.shelf || "") : "", url: "", text: "",
                            cut: false, error: "" };
        reader.client.request("GET", "/library/page?path=" + encodeURIComponent(wanted) + "&archive=" + encodeURIComponent(book), null, function(data) {
            if (reader.article && reader.article.path === wanted) {
                reader.article = Object.assign({}, reader.article, { loading: false, url: data.url,
                                                 archive: data.archive, shelf: data.shelf });
            }
        }, function(data) {
            if (reader.article && reader.article.path === wanted) {
                reader.article = Object.assign({}, reader.article, { loading: false,
                                                 error: data.error || Messages.i18n("The article could not be read.") });
            }
        });
    }

    /** The article's page followed a link: the header shows the article now in view. */
    function shown(title, path) {
        if (reader.article && (reader.article.title !== title || reader.article.path !== path)) {
            reader.article = Object.assign({}, reader.article, { title: title, path: path });
        }
    }

    /** Where web pages cannot be shown: the article as light Markdown (`/library/article`). */
    function loadText() {
        if (!reader.article) {
            return;
        }
        const wanted = reader.article.path;
        reader.article = Object.assign({}, reader.article, { loading: true });
        reader.client.request("GET", "/library/article?path=" + encodeURIComponent(wanted)
                + "&archive=" + encodeURIComponent(reader.article.archive || ""), null, function(data) {
            if (reader.article && reader.article.path === wanted) {
                reader.article = Object.assign({}, reader.article, { loading: false, title: data.title,
                                                 text: data.text, cut: data.cut, error: "" });
            }
        }, function(data) {
            if (reader.article && reader.article.path === wanted) {
                reader.article = Object.assign({}, reader.article, { loading: false,
                                                 error: data.error || Messages.i18n("The article could not be read.") });
            }
        });
    }

    function close() {
        reader.article = null;
    }
}
