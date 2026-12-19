//! Tests for the `read` verdict of `run_command` (`shell_reads::reads` and the
//! modules it delegates to).
//!
//! Every case was carried over from Happy Bot KDE `tests/test_shell_reads.py`
//! (the forms of each program and of the line that must and must not be reads)
//! and from the `read`-verdict cases of `tests/test_shell_risk.py`, with the
//! reference's own verdicts. `EARLIER_*` keep the cases of the narrower Rust
//! allowlist this port replaced, except "cat $FILE", "ls $(pwd)" and "(ls)",
//! which the reference reads. The tables are generated from the reference
//! sources and kept unformatted so each fits in a few lines; nothing is run.

use super::shell_read_forms::{ALWAYS, RULES};
use super::shell_read_scripts::sed_runs;
use super::shell_reads::reads;

#[rustfmt::skip]
const REFERENCE_READS: &[&str] = &[
    "find . -name '*.txt' -type f", "find ~ -maxdepth 2 -size -10k -mtime -7 -print",
    "find . -name -delete", "find . \\( -name a -o -name b \\) -print0",
    "find . -newermt 2026-01-01 -printf '%p\n'", "find $HOME -empty", "sed -n 5p f",
    "sed -n '/a/,/b/p' f", "sed 's|/usr|/opt|;s/x/y/2g' f", "sed -n '$=' f", "sed '/x/{p;q}' f",
    "sed -ne 3p f", "sed --expression=p -n f", "sed -n '\\,a,p' f", "sed 2q f",
    "sed 'a text; w out' f", "awk '{print $1}' f", "awk -F: -v n=3 'NR<=n {print $1}' /etc/passwd",
    "awk '$3 > 100 {print $1}' f", "awk '/a|b/ && !/c/' f", "awk '{ print ($3 - $2) / 2 }' f",
    "awk '{ printf(\"%d\\n\", $1 > 2) }' f", "awk '/[0-9]+/ {n++} END {print n/NR}' f",
    "awk 'BEGIN { print \"a > b | c\" }'", "awk -e '{print}' f", "git status",
    "git --no-pager log --oneline -5 --since yesterday", "git log -n 3 --format=%h -- src",
    "git show --stat HEAD~1", "git diff --cached -- f", "git log @{upstream}..HEAD",
    "git show stash@{0}", "git branch", "git branch -a --contains HEAD",
    "git branch --list 'feature/*'", "git tag -l 'v*'", "git remote -v",
    "git remote get-url origin", "git remote show -n origin", "git stash list",
    "git config --get user.name", "git config user.name", "git config list",
    "git reflog show --date=iso", "git rev-list --count HEAD", "git shortlog -sn HEAD",
    "git cat-file -p HEAD", "git -c color.ui=never grep -n -e x -- src", "git describe --tags",
    "tar -tf a.tar", "tar tzf a.tar.gz", "tar -tvf a.tar --wildcards '*.txt'",
    "tar -xOf a.tar member", "tar --extract --to-stdout --file=a.tar member",
    "tar -t -f a.tar -C /tmp", "tar --exclude x -tf a.tar", "less f", "less -N +G f",
    "less -p pattern f", "less -S --chop-long-lines -x4 f", "less +/needle f", "nmcli",
    "nmcli -t device status", "nmcli dev show wlan0", "nmcli -f SSID device wifi list",
    "nmcli c show --active", "nmcli general hostname", "nmcli radio wifi",
    "nmcli networking connectivity", "nmcli monitor", "ip a", "ip -4 addr show dev eth0",
    "ip --brief link", "ip r s", "ip route get 1.1.1.1", "ip -s -s neigh ls", "ip monitor all",
    "ip -j -p addr", "pacman -Q", "pacman -Qi vlc", "pacman -Qu --dbonly", "pacman -Ss vlc",
    "pacman -Sii vlc", "pacman -Sl core", "pacman -F file", "pacman -Fl vlc",
    "pacman --query --info vlc", "pacman -T vlc", "systemctl status x", "systemctl --user --failed",
    "systemctl list-units --type=service --state running", "systemctl show -p MainPID --value x",
    "journalctl -u x -n 50", "journalctl -b -1 -p err", "journalctl -fu x",
    "loginctl show-session 2 -p Type", "hostnamectl hostname", "timedatectl show",
    "busctl --user tree org.x", "test -f x", "[ -d x ]", "[ \"$HOME\" = /root ]", "[ 3 -eq 3 ]",
    "[[ -f x ]]", "[[ $x == y* ]]", "[[ ! -d x ]]", "xxd f", "xxd -l 16 -c 8 f", "xxd -r f",
    "uniq -c f", "sort -u f", "date -d \"$(stat -c %y f)\" +%s", "printf '%s\n' \"$HOME\"",
    "command -v ls cat", "xclip -selection clipboard -o", "wl-paste -t text/plain",
    "xdg-user-dir DOWNLOAD", "qdbus6 --system org.x /x", "kscreen-doctor -o", "tree -a -L 2 src",
    "yq -o=json . f", "rg -n -e pattern -g '*.py' src", "file -b -- *", "blkid -c /dev/null",
    "pgrep -af bash", "cat $(ls)", "echo $nothing {a,b} *", "ls $_", "grep x $(cat list) *.py",
    "sort ./*.txt", "sort -- *.txt", "sort \"$HOME/f\"", "sort $HOME/f", "sort -k \"$(echo 1)\" f",
    "sort -k1 \"$HOME\"", "sort $'a\\tb'", "sort ${XDG_DATA_HOME:-$HOME/.local/share}/f",
    "sort \"a$(date)\"", "ls # the rest is a comment", "ls \\\n  -la \\\n  | wc -l",
    "echo $((1+2)) ${HOME} ${#HOME} $'a\\nb'", "cat <<< \"$HOME\"", "wc -l < f", "(cd /tmp; ls)",
    "{ ls; pwd; }", "ls & pwd", "ls |& wc -l", "echo \"$(ls | wc -l) files\"", "echo `date`",
    "echo 'it''s' \"a 'b'\" \\$HOME", "ls > /dev/null", "ls 2>/dev/null", "ls >/dev/null 2>&1",
    "ls &>/dev/null", "ls >&2", "ls 2>&-", "ls >> /dev/null", "ls > /dev/stderr", "/usr/bin/ls",
    "/bin/cat f", "\"ls\" -la", "l\\s", "time ls", "timeout -s KILL 5 ls", "nice -n 5 ls",
    "command ls", "builtin echo x", "! grep -q x f", "LC_ALL=C TZ=UTC date",
];

#[rustfmt::skip]
const REFERENCE_NOT_READS: &[&str] = &[
    "find . -delete", "find . -exec rm {} ;", "find . -ok rm {} ;", "find . -fprint out",
    "find . -fls out", "find . -empty -delete", "find . -unknown", "find * -name x",
    "find . -name $nothing -delete", "sed -i s/a/b/ f", "sed --in-place=.bak s/a/b/ f",
    "sed 'w out' f", "sed -n '/x/w out' f", "sed 's/a/b/w out' f", "sed -f script f",
    "sed 1e\\ date f", "sed 's/a/b/e' f", "sed e f", "sed -nes/a/b/w\\ out p f",
    "sed -n 'b x w out' f", "sed -n \"$script\" f", "sed -n $p 'w out' f", "sed -n 's/a/b' f",
    "sed -n 'k' f", "sed --debug-all p f", "awk '{print > \"out\"}' f",
    "awk '{print >> \"out\"}' f", "awk '{print | \"sh\"}' f", "awk 'BEGIN{system(\"date\")}'",
    "awk '\"date\" | getline' f", "awk -f prog f", "awk -i inplace '{print}' f",
    "awk -v x=1 -o '{print}' f", "awk '{ print $1,\n $2 > \"out\" }' f",
    "awk '/\"/ { print > \"out\" } /\"/' f", "awk 'if (x) /\"/ ; print > \"o\" ; /\"/'",
    "awk '{ x = getline / 2 ; print > \"out\" ; y = 1 / 2 }' f",
    "awk '/[/\"]/ { print > \"out\" } /[\"]/' f", "awk 'BEGIN { f = \"system\"; @f(\"date\") }'",
    "awk -e '{print' -e '> \"out\"}' f", "awk $nothing '{print > \"out\"}' f", "awk \"$program\" f",
    "awk '{ print \\\n > \"out\" }' f", "git diff --output=x", "git rev-list --output=x HEAD",
    "git log --format --output=x", "git log -n -5 --output=x", "git log --ext-diff",
    "git log -p --textconv", "git log --show-signature", "git -c core.pager=sh log",
    "git -c alias.x=!sh x", "git --exec-path=. status", "git branch new", "git branch -d old",
    "git branch --no-sort new", "git branch --unset-upstream", "git tag v1", "git tag -v v1",
    "git remote add o url", "git remote show origin", "git stash", "git stash pop",
    "git config user.name Zed", "git config edit", "git config --unset x.y",
    "git reflog expire --all", "git reflog delete HEAD@{1}", "git shortlog -n --output=x",
    "git grep -O x", "git cat-file --textc HEAD:f", "git $nothing status", "git commit -m x",
    "git help log", "git log $(cat revs)", "tar -xf a.tar", "tar -cf a.tar x",
    "tar --exclude -O -xf a.tar", "tar -xf a.tar -C -O", "tar -tf a.tar --to-command=sh",
    "tar -I sh -tf a.tar", "tar -tf host:a.tar", "tar -tvf a.tar --index-file=out",
    "tar xfC a.tar /tmp", "less -o out f", "less -Px$o out f", "less -b100o out f",
    "less '+!date' f", "less '+/a\n!date\n' f", "less -k keys f", "less --lesskey-src=keys f",
    "less --log=out f", "less -p 'a$oout' f", "nmcli radio wifi off", "nmcli radio wifi o",
    "nmcli -t connection delete Home", "nmcli c up Home", "nmcli general hostname new",
    "nmcli general reload", "nmcli device set wlan0 managed no", "nmcli d s",
    "nmcli device wifi connect X", "nmcli networking off", "nmcli -a c show", "nmcli agent",
    "ip link s eth0 down", "ip -b file", "ip -batch file", "ip --batch file",
    "ip m add 01:00:5e:00:00:01 dev eth0", "ip link set eth0 down", "ip netns exec ns sh",
    "ip a flush dev eth0", "ip -force route del default", "pacman -S vlc", "pacman -Sc",
    "pacman -Sy", "pacman -Syi vlc", "pacman -Sw vlc", "pacman -Fy", "pacman -Rns vlc",
    "pacman -Qi vlc -S vlc", "pacman -Sbs", "pacman -U f.pkg", "pacman -Dk", "pacman -QL vlc",
    "pacman -Q --sync", "systemctl restart x", "systemctl -H host status x", "systemctl edit x",
    "systemctl status x --kill-whom=all", "journalctl --rotate", "journalctl --cursor-file=c",
    "journalctl -n -5 --rotate", "loginctl lock-session", "loginctl -H h list-sessions",
    "hostnamectl hostname new", "timedatectl set-ntp true", "busctl call org.x /x org.x M",
    "busctl --address=unixexec:path=/tmp/x list", "test -v 'a[$(date)]'", "[ -v 'a[$(date)]' ]",
    "[[ -v x ]]", "[[ 'a[$(date)]' -eq 0 ]]", "[[ a =~ b ]]", "[[ a && echo -eq 'x[$(date)]' ]]",
    "[[ -f x", "test $(echo -v) x", "xxd f out", "xxd f -u", "xxd $HOME/f", "xxd -skip -s f out",
    "xxd -g ./* 2", "uniq f out", "uniq -- $(ls)", "sort -o out f", "date -s now", "printf -v X y",
    "printf $(echo -v X) y", "command ls > out", "xclip f", "xclip -selection -o",
    "wl-paste -w cat", "xdg-user-dir 'A_DIR:-}; date; echo ${B'", "qdbus6 org.x /x M",
    "kscreen-doctor -d off", "tree -Lo 2 out", "tree -R -L 1", "yq -I -i . f", "rg --pre=sh x",
    "file *", "blkid -c /tmp/c", "env ls", "sort $(cat list)", "sort \"$(cat list)\"",
    "sort $nothing f", "sort $HOME-o out f", "sort -k $HOME f", "sort -k$HOME f",
    "sort -k $(echo 1 -o out) f", "sort *.txt", "sort {a,b}", "sort $_", "sort $'\\x2do' out f",
    "sort $((0-1)) f", "sort ${HOME:--o} f", "sort ${nothing:-x} f", "sort $1-o out f",
    "uniq $HOME/f", "sort -S $nothing -k -o out f", "sort -k ./* f", "cat <(date)",
    "cat <<EOF\nx\nEOF", "f() { date; }; f", "if true; then ls; fi", "for f in *; do cat $f; done",
    "case x in x) ls;; esac", "((x=1))", "echo $((x[$(date)]))", "echo $(( $(date) + 1 ))",
    "echo $[1+1]", "X=1", "X=1 ls", "PATH=. ls", "echo ${x:=1}", "echo ${x@P}",
    "echo ${x:-'}'} $(date) \\'", "echo $'\\'' $(touch x) \\'", "echo `echo \\`date\\``",
    "ec\\\nho x", "echo \"$\\\n(date)\"", "echo \"$(echo # )\ntouch x)\"", "ls {x}>/dev/null",
    "ls )", "echo 'unfinished", "ls > f", "ls >> f", "ls 2> f", "ls &> f", "ls >& f", "ls >| f",
    "ls <> f", "ls > /dev/null2", "ls > \"$HOME/f\"", "ls > $(echo /dev/null)", "ls >",
    "cat < /dev/tcp/example.org/80", "./ls", "/tmp/ls", "~/bin/ls", "$HOME/bin/ls", "$program",
    "\"$(command -v ls)\"", "l*", "lsx", "sudo ls", "sh -c ls", "xargs ls", "tee f", "",
    "timeout 5 rm x", "timeout $t ls", "command -p rm x", "nice", "time", "env ls",
    "builtin eval ls", "LD_PRELOAD=x ls", "LC_ALL=$(date) ls", "nohup ls", "exec ls",
];

#[rustfmt::skip]
const RISK_READS: &[&str] = &[
    "command -v ls", "cd /tmp && ls", "tar -tf a.tar", "wl-paste", "xclip -o", "LC_ALL=C ls",
    "pacman -Qu --dbonly", "journalctl -u x", "journalctl -b -1 -p err --no-pager",
    "journalctl --user -u x -n 50 --since '1 hour ago'", "git log", "git log --oneline -5",
    "git log --pretty=format:%h --since=yesterday -- src", "git diff --stat HEAD~1",
    "git show HEAD:file", "git status -sb", "git blame -L 1,5 file", "git grep -n pattern",
    "git reflog", "git rev-parse --abbrev-ref HEAD",
    "git -C /tmp/repo log --oneline @{upstream}..HEAD", "git ls-files", "git branch -a",
    "sed -n 5p f", "sed -n '1,10p' f", "sed 's/a/b/g' f", "sed -e 's/a/b/' -e '/c/d' f",
    "sed ':a;N;$!ba;s/\\n/,/g' f", "awk '{print $1}' f", "awk -F: '{print $1}' /etc/passwd",
    "awk 'NR==2 {print $3}' f", "awk '/foo|bar/ {print}' f", "awk '{s+=$1} END {print s/NR}' f",
    "rg pattern", "rg -n -i pattern src", "rg --files -g '*.py'", "kscreen-doctor -o",
    "kscreen-doctor -j", "nmcli -t device status",
    "nmcli -t -f ACTIVE,SSID connection show --active", "nmcli device wifi list",
    "nmcli general status", "nmcli", "ip a", "ip -4 addr show dev eth0", "ip route", "ip -br link",
    "systemctl status x", "systemctl --user list-units --all", "systemctl is-active x",
    "systemctl --failed", "find . -name '*.txt' -type f",
    "find /tmp -maxdepth 2 -newer f -size -10k -print", "sort -rn -k2 f", "sort -t: -k1,1 f",
    "uniq -c", "ls | sort | uniq -c | sort -rn | head", "date", "date +%F", "date -d yesterday +%s",
    "hostname", "hostname -f", "file notes.txt", "file -b --mime-type f", "dmesg | tail",
    "dmesg -T --level=err", "tree -L 2", "less file", "xxd f | head", "xxd -l 16 f", "yq . f.yml",
    "busctl list", "qdbus6 org.kde.plasmashell /PlasmaShell", "pactl list short sinks",
    "wpctl status", "loginctl list-sessions", "hostnamectl", "timedatectl", "flatpak list --app",
    "pacman -Qi vlc", "pacman -Ss vlc", "pacman -F file", "printf '%s\n' a", "test -f x && cat x",
    "[ -d x ] || echo no", "blkid", "sensors", "vulkaninfo --summary", "time ls", "timeout 5 ls",
    "(cd /tmp; ls)", "ls $HOME", "cat \"$HOME/notes.txt\"", "echo \"$(date)\"",
    "ls -la $(command -v ls)", "cat ${XDG_CONFIG_HOME:-$HOME/.config}/kdeglobals",
    "grep -i \"placement\\|Position\" ~/.config/plasma-org.kde.plasma.desktop-appsrcrc 2>/dev/null || cat x 2>/dev/null",
    "grep -A5 -i \"\\[org.kde.plasma.panel\\]\" ~/.config/plasmarc",
    "echo \"===localerc===\"; cat ~/.config/plasma-localerc; echo \"===appletsrc===\"; grep -i \"x\" ~/.config/y 2>/dev/null",
    "ls ~/.local/share/plasma/plasmoids 2>/dev/null; find ~/.config -iname \"*.src\" 2>/dev/null | grep -i \"panel\" | head",
    "find ~/.config ~/.local -maxdepth 4 -name \"*.src\" 2>/dev/null | grep -iv \"cache\\|chromium\"",
    "sleep 3; grep -B1 -A2 x ~/.config/y; systemctl --user status plasma-plasmashell.service --no-pager | head -3",
    "git status", "git log --oneline -5", "pacman -Qi firefox", "sed -n 1,5p file.txt",
    "ls 2>&1 | wc -l", "kreadconfig6 --file kdeglobals --group General --key ColorScheme",
    "qdbus6 org.kde.plasmashell", "journalctl --user -n 20", "nmcli device wifi list",
    "echo $(ls ~)", "ls -la $(command -v x 2>/dev/null) 2>/dev/null",
    "ls $(ls /tmp 2>/dev/null | head -1) 2>/dev/null", "cat notes.txt \\\n  | grep a \\\n  | wc -l",
    "{ ls; }",
    "find /usr/share/wallpapers ~/Pictures/Wallpapers 2>/dev/null -maxdepth 2 \\( -iname '*.jpg' -o -iname '*.png' \\) | head -n 60",
];

#[rustfmt::skip]
const RISK_NOT_READS: &[&str] = &[
    "sed -n '1e date' notes.txt", "sed 's/a/b/e' f", "sort --compress-program=sh f",
    "rg --pre sh pattern", "kscreen-doctor output.HDMI-A-1.disable",
    "nmcli -t connection delete Home", "git diff --output=/tmp/x", "pacman -Sc", "date -s tomorrow",
    "file -C -m magic", "uniq a b", "xxd a b", "tree -o x", "yq -i .a=1 f.yml",
    "journalctl --vacuum-time=1s", "journalctl --rotate", "journalctl --flush",
    "awk -i inplace '{print}' f", "awk -f prog f", "awk '\"date\" | getline x; {print x}' f",
    "git reflog expire --expire=now --all", "git reflog delete HEAD@{1}", "git grep -Oless pattern",
    "git grep --open-files-in-pager pattern", "git -c diff.external=sh diff",
    "git -c core.pager=sh log", "git branch --unset-upstream", "less -o out file",
    "vulkaninfo --html", "ag --pager sh pattern", "hostname newname", "dmesg -C", "xxd -r a b",
    "printf -v PATH /tmp; ls", "ip -batch file", "nmcli general hostname newname",
    "./cat notes.txt", "/tmp/bin/ls", "$HOME/bin/ls", "ls <> out.txt", "echo ${PATH:=/tmp}",
    "git log --output=out.txt", "git shortlog --output=out.txt HEAD",
    "git blame --output=out.txt f", "git cat-file --textconv HEAD:f", "git status --help",
    "sed --expression='w out.txt' f", "sed -n '1W out.txt' f", "sed -n 's/a/b/gw out.txt' f",
    "sed -n -f script.sed f", "awk -o 'BEGIN{}'", "awk -l readfile 'BEGIN{}'",
    "awk 'BEGIN { f = \"system\"; @f(\"date\") }'", "awk '{ print |& \"sh\" }' f",
    "busctl --address=unixexec:path=/tmp/x list", "busctl --host=h list",
    "qdbus6 --bus unixexec:path=/tmp/x", "systemctl --host=h status x",
    "timedatectl status set-ntp true", "pactl -n list set-sink-mute 0 1", "nmcli -t radio wifi off",
    "nmcli general logging level DEBUG", "nmcli general reload", "nmcli -t device disconnect wlan0",
    "ip -b file", "pacman -Fy", "pacman -Syi vlc", "kscreen-doctor --dpms off",
    "kscreen-doctor -o output.1.disable", "journalctl --cursor-file=out.txt",
    "journalctl --vacuum-size=1M", "dmesg -c", "dmesg -n 1", "hostname -F file",
    "date 010112002030", "blkid -g", "sensors -s", "vulkaninfo --json", "vulkaninfo -o out.txt",
    "tree -R -L 1", "yq -s .a f.yml", "rg --hostname-bin sh pattern", "less -O out file",
    "less '+!date' file", "less -k keys file", "sort --compress-program sh f", "xxd a -u",
    "xdg-user-dir 'A_DIR:-}; date; echo ${B'", "uniq *.txt", "sort *.txt",
    "echo \"names.txt -o out.txt\"; sort $_", "sort $nothing-o out.txt f", "uniq f }",
    "cat < /dev/tcp/example.org/80", "sed -i 's/^location=5$/location=8/' ~/.config/x",
    "mkdir -p ~/x", "cat a | tee b", "ls > /tmp/out.txt",
    "qdbus6 org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.evaluateScript 'x'",
    "git commit -m x", "systemctl --user restart foo", "awk '{print > \"f\"}' x",
    "find . -exec ls {} \\;", "X=1 ls", "kwriteconfig6 --file kdeglobals --group KDE --key x y",
    "python3 script.py", "mkdir -p a \\\n  && touch a/b", "sed -n '1e date' notes.txt",
    "sed 's/a/b/e' notes.txt", "sed -n 'e' notes.txt",
];

#[rustfmt::skip]
const EARLIER_READS: &[&str] = &[
    "wc -l /home/u/Documents/crew-list.txt", "ls -la ~/Downloads 2>/dev/null | head -5",
    "cat 'a file.txt' && echo done", "git status && git log --oneline -3",
    "find . -name '*.txt' -type f", "LC_ALL=C sort -n data.txt | uniq -c", "date +%F",
    "grep -r needle . > /dev/null 2>&1", "du -sh * | sort -h",
];

#[rustfmt::skip]
const EARLIER_NOT_READS: &[&str] = &[
    "touch x", "echo hi > notes.txt", "find . -delete", "find . -exec rm {} ;",
    "sort -o out.txt in.txt", "uniq in.txt out.txt", "git commit -m x", "git diff --output=x",
    "date -s 2020-01-01", "PATH=/tmp ls", "cat <<EOF", "env rm x", "./script.sh",
    "for f in a; do echo $f; done", "git log *", "",
];

fn check(lines: &[&str], expected: bool) {
    let wrong: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| reads(line) != expected)
        .collect();
    assert!(
        wrong.is_empty(),
        "expected reads = {expected} for {wrong:#?}"
    );
}

#[test]
fn the_reference_forms_read() {
    check(REFERENCE_READS, true);
    check(RISK_READS, true);
    check(EARLIER_READS, true);
}

#[test]
fn the_reference_changes_are_not_reads() {
    check(REFERENCE_NOT_READS, false);
    check(RISK_NOT_READS, false);
    check(EARLIER_NOT_READS, false);
}

#[test]
fn sed_runs_gives_the_commands_a_script_names() {
    assert_eq!(sed_runs(&["-n", "1e date", "notes.txt"]), ["date"]);
    let commands = sed_runs(&["-i.bak", "-e", "p", "-e", "/a/{e rm -rf x\n}", "notes.txt"]);
    assert_eq!(commands, ["rm -rf x"]);
    assert_eq!(
        sed_runs(&["--expression=$e ls -la", "-f", "more.sed"]),
        ["ls -la"]
    );
    // Runs what the line turned into: nothing to show.
    assert!(sed_runs(&["s/a/b/e", "notes.txt"]).is_empty());
    // The text of an "a" command.
    assert!(sed_runs(&["-n", "a text; e date", "notes.txt"]).is_empty());
}

#[test]
fn the_tables_name_programs_once() {
    let names: Vec<&str> = ALWAYS.iter().chain(RULES.keys()).copied().collect();
    assert!(ALWAYS.iter().all(|name| !RULES.contains_key(name)));
    for name in &names {
        assert!(
            name.chars()
                .all(|c| c.is_alphanumeric() || "_.[-".contains(c)),
            "{name}"
        );
    }
    // No shell, interpreter or wrapper is a reading program.
    let never = [
        "sh", "bash", "python", "python3", "perl", "sudo", "xargs", "eval", "exec", "tee", "cp",
        "mv", "rm", "curl", "wget", "ssh", "vim", "nano",
    ];
    assert!(never.iter().all(|name| !names.contains(name)));
}

#[test]
fn the_reference_quirks_are_kept() {
    // Python's `\w` and `str.isdigit()` decide words, digits and awk's division the same way here.
    check(
        &[
            "2²>&1 | wc",
            "ls ²",
            "awk 'f (x)² /\"/ ; print > \"o\" ; /\"/'",
        ],
        true,
    );
    check(
        &[
            "awk '²/foo|bar/ {print}' f",
            "awk '{ x = a\u{301}system(\"date\") }'",
        ],
        false,
    );
    // The second address of a sed range is closed by the first one's mark, as the reference's
    // regular expression (its pattern written twice, one `\1`) has it.
    check(&["sed -n '\\,a,,\\;b,p' f"], true);
    check(
        &[
            "sed '{1,\\,a,i~' f",
            "sed -n '\\,a,,\\;b;p' f",
            "sed -n '1,\\;b;p' f",
        ],
        false,
    );
}
