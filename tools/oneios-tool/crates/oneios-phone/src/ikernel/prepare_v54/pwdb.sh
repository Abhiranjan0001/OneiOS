# Generate the rootless password databases used by libiosexec.
# Run as root by launchd. Never replace an existing database.
set -eu
root=${1:-/var/jb}
PATH="$root/usr/bin:$root/usr/sbin:/var/jb/usr/bin:/var/jb/usr/sbin:/usr/bin:/bin:/usr/sbin:/sbin"
export PATH
etc="$root/etc"
if [ -f "$etc/pwd.db" ] && [ -f "$etc/spwd.db" ]; then
    exit 0
fi
[ -r "$etc/master.passwd" ] && [ -x "$root/usr/sbin/pwd_mkdb" ] || exit 1
umask 077
tmp=$(mktemp -d "$etc/.oneios-pwdb.XXXXXXXX")
cleanup() {
    rm -f "$tmp/master.passwd" "$tmp/passwd" "$tmp/pwd.db" "$tmp/spwd.db"
    rmdir "$tmp"
}
trap cleanup 0
trap 'exit 1' HUP INT TERM
cp "$etc/master.passwd" "$tmp/master.passwd"
"$root/usr/sbin/pwd_mkdb" -d "$tmp" "$tmp/master.passwd"
chmod 644 "$tmp/pwd.db"
chmod 600 "$tmp/spwd.db"
for db in pwd.db spwd.db; do
    if [ ! -e "$etc/$db" ]; then
        ln "$tmp/$db" "$etc/$db" || [ -f "$etc/$db" ]
    fi
done
