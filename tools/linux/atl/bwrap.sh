#!/bin/sh
# In place of bwrap in the ATL tree. Only glycin (gdk-pixbuf's image
# loaders) runs it, to put each loader in a sandbox justOS cannot give:
# the app is in its own container already. glycin 2.2.6 starts bwrap even
# with GLYCIN_DISABLE_SANDBOX=1 (atl-run sets it), so the program at the end
# of bwrap's options runs directly.
while [ $# -gt 0 ]; do
    case "$1" in
    --ro-bind | --ro-bind-try | --bind | --bind-try | --dev-bind | --dev-bind-try | --setenv | --symlink) shift 3 ;;
    --unshare-* | --share-net | --die-with-parent | --clearenv | --new-session | --as-pid-1) shift ;;
    --) shift; break ;;
    --*) shift 2 ;;
    *) break ;;
    esac
done
exec "$@"
