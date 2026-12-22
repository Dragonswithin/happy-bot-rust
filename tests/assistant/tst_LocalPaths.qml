// localPaths.js and answerParts.js take paths of Linux and Windows apart. Pure
// functions, so both kinds are checked on either system.
import QtQuick
import QtTest
import "../ui/localPaths.js" as LocalPaths
import "../ui/answerParts.js" as AnswerParts

TestCase {
    name: "LocalPaths"
    function test_links_data() {
        return [
            {tag: "linux", path: "/home/ken/Café 100% #1?.txt", url: "file:///home/ken/Caf%C3%A9%20100%25%20%231%3F.txt"},
            {tag: "backslash in a Linux name", path: "/home/ken/a\\b", url: "file:///home/ken/a%5Cb"},
            {tag: "windows", path: "C:\\Users\\Ken B\\#1.txt", url: "file:///C:/Users/Ken%20B/%231.txt"},
            {tag: "drive", path: "D:\\", url: "file:///D:/"},
        ]
    }
    function test_links(data) {
        compare(LocalPaths.url(data.path), data.url)
        compare(LocalPaths.path(data.url), data.path)
        // What the file dialogs hand over.
        compare(LocalPaths.path(Qt.url(data.url)), data.path)
    }
    function test_otherLinksAreNoPaths() {
        for (const link of ["", null, undefined, "https://example.org/a", "file://server/share", "/home/ken", "file:///bad%"])
            compare(LocalPaths.path(link), "")
        compare(LocalPaths.url(""), "")
    }
    function test_parts() {
        compare(LocalPaths.name("/home/ken/a.tar.GZ"), "a.tar.GZ")
        compare(LocalPaths.extension("/home/ken/a.tar.GZ"), "gz")
        compare(LocalPaths.extension("/home/ken.d/notes"), "")
        compare(LocalPaths.folder("/home/ken/a"), "/home/ken")
        compare(LocalPaths.folder("/a"), "/")
        compare(LocalPaths.name("/home/a\\b"), "a\\b")
        compare(LocalPaths.name("C:\\Users\\ken\\tax.PDF"), "tax.PDF")
        compare(LocalPaths.extension("C:\\Users\\ken\\tax.PDF"), "pdf")
        compare(LocalPaths.folder("C:\\Users\\ken"), "C:\\Users")
        compare(LocalPaths.folder("C:\\Users"), "C:\\")
        compare(LocalPaths.name(LocalPaths.folder("C:\\Users\\ken\\a.txt")), "ken")
    }
    function test_home() {
        compare(LocalPaths.short("/home/ken/a", "/home/ken"), "~/a")
        compare(LocalPaths.short("/home/ken", "/home/ken"), "~")
        compare(LocalPaths.short("/home/kenneth/a", "/home/ken"), "/home/kenneth/a")
        compare(LocalPaths.short("/home/ken\\a", "/home/ken"), "/home/ken\\a")
        compare(LocalPaths.short("/home/ken", ""), "/home/ken")
        compare(LocalPaths.short("C:\\Users\\ken\\a", "C:\\Users\\ken"), "~\\a")
        compare(LocalPaths.short("C:\\Users\\kenneth", "C:\\Users\\ken"), "C:\\Users\\kenneth")
    }
    function test_filesInAnswers() {
        const linux = AnswerParts.split("- `/etc/hosts`\n- ~/a b.txt\n", "/home/ken")
        compare(linux[0].kind, "files")
        compare(linux[0].paths, ["/etc/hosts", "/home/ken/a b.txt"])
        const windows = AnswerParts.split("1. `C:\\Users\\ken\\a.txt`\n2. ~\\b.txt\n3. D:/c.txt", "C:\\Users\\ken")
        compare(windows[0].paths, ["C:\\Users\\ken\\a.txt", "C:\\Users\\ken\\b.txt", "D:/c.txt"])
        // On Linux these are words, no files to open.
        compare(AnswerParts.split("C:\\a.txt\nC:\\b.txt", "/home/ken")[0].kind, "text")
    }
}
