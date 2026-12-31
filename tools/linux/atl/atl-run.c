/* atl-run: opens an Android app (.apk) with the Android Translation Layer
 * (ATL), which lives in a tree of its own: Alpine Linux's packages of it
 * and of what it needs (musl, GTK 4, ART), unpacked into /opt/android by
 * the store (tools/linux/atl.sh builds the archive).
 *
 * The tree has its own /usr, so the app runs shut into it with chroot, as
 * a container: first the system's /dev, /proc and /sys, the user's /home
 * and the Wayland socket's folder are bound into it (mount with MS_BIND,
 * in a mount namespace of its own), then /etc/resolv.conf and the time
 * zone, so the app has the network and the clock of the system. An .apk
 * outside /home (or with a short path) is bound under
 * /run/android-translation-layer.
 *
 * Usage: atl-run [--root <tree>] <app.apk> [ATL options...]
 * Built static with musl-gcc, so it runs before the tree is entered. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <unistd.h>

static const char *root = "/opt/android";

static void die(const char *what) {
    fprintf(stderr, "atl-run: %s: %s\n", what, strerror(errno));
    exit(127);
}

/* Makes every folder of `path` (an absolute path) that is missing. */
static void folders(const char *path) {
    char buf[PATH_MAX];
    snprintf(buf, sizeof buf, "%s", path);
    for (char *p = buf + 1; *p; p++) {
        if (*p == '/') {
            *p = 0;
            mkdir(buf, 0755);
            *p = '/';
        }
    }
    mkdir(buf, 0755);
}

/* Copies the file `from` over `to`; 1 when done. */
static int copy(const char *from, const char *to) {
    int in = open(from, O_RDONLY);
    if (in < 0)
        return 0;
    int out = open(to, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (out < 0) {
        close(in);
        return 0;
    }
    char buf[4096];
    ssize_t n;
    int ok = 1;
    while ((n = read(in, buf, sizeof buf)) > 0)
        if (write(out, buf, n) != n) { ok = 0; break; }
    close(in);
    close(out);
    return ok && n == 0;
}

/* Binds `what` (of the system) at the same place inside the tree. */
static void bind(const char *what, const char *at) {
    struct stat st;
    if (stat(what, &st) != 0)
        return;
    char in[PATH_MAX];
    snprintf(in, sizeof in, "%s%s", root, at);
    if (S_ISDIR(st.st_mode)) {
        folders(in);
    } else {
        char dir[PATH_MAX];
        snprintf(dir, sizeof dir, "%s", in);
        char *slash = strrchr(dir, '/');
        if (slash) { *slash = 0; folders(dir); }
        int fd = open(in, O_WRONLY | O_CREAT, 0644);
        if (fd >= 0) close(fd);
    }
    if (mount(what, in, NULL, MS_BIND | MS_REC, NULL) == 0)
        return;
    /* A file the kernel makes up as it is read (justOS's /etc/hosts) has
     * nothing to bind: a copy of it does as well. */
    if (!S_ISDIR(st.st_mode) && copy(what, in))
        return;
    fprintf(stderr, "atl-run: bind %s: %s\n", what, strerror(errno));
}

/* ART takes the time zone's name from /etc/timezone, without which the apps
 * keep to UTC (with the zones' data, see ANDROID_DATA below): the tree gets
 * the name the system's /etc/localtime links to
 * (/usr/share/zoneinfo/Europe/Rome). */
static void zone(const char *root) {
    char link[PATH_MAX];
    ssize_t len = readlink("/etc/localtime", link, sizeof link - 1);
    if (len <= 0)
        return;
    link[len] = 0;
    const char *name = strstr(link, "zoneinfo/");
    if (!name || !name[9])
        return;
    name += 9;
    char path[PATH_MAX], old[256] = "";
    snprintf(path, sizeof path, "%s/etc/timezone", root);
    FILE *f = fopen(path, "r");
    if (f) {
        if (!fgets(old, sizeof old, f))
            old[0] = 0;
        fclose(f);
    }
    old[strcspn(old, "\n")] = 0;
    if (strcmp(old, name) == 0)
        return;
    f = fopen(path, "w");
    if (f) {
        fputs(name, f); /* libcore takes the whole file as the name */
        fclose(f);
    }
}

int main(int argc, char **argv) {
    int i = 1;
    if (i + 1 < argc && strcmp(argv[i], "--root") == 0) {
        root = argv[i + 1];
        i += 2;
    }
    /* --exec runs another program of the tree in the same container, to
     * look into it (gdk-pixbuf-csource on a PNG, say). */
    int exec = i + 1 < argc && strcmp(argv[i], "--exec") == 0;
    if (exec)
        i++;
    if (i >= argc) {
        fprintf(stderr, "usage: atl-run [--root <tree>] <app.apk> [ATL options...]\n"
                        "       atl-run [--root <tree>] --exec <program> [args...]\n");
        return 2;
    }
    char apk[PATH_MAX];
    if (exec)
        snprintf(apk, sizeof apk, "%s", argv[i]);
    else if (!realpath(argv[i], apk))
        die(argv[i]);
    char cwd[PATH_MAX] = "/";
    if (!getcwd(cwd, sizeof cwd))
        strcpy(cwd, "/");

    if (unshare(CLONE_NEWNS) != 0)
        die("unshare");
    mount(NULL, "/", NULL, MS_REC | MS_PRIVATE, NULL);
    const char *system[] = {"/dev", "/proc", "/sys", "/home", "/etc/resolv.conf", "/etc/localtime", "/etc/hosts"};
    for (unsigned k = 0; k < sizeof system / sizeof *system; k++)
        bind(system[k], system[k]);
    const char *run = getenv("XDG_RUNTIME_DIR");
    if (run && *run && strncmp(run, "/home/", 6) != 0)
        bind(run, run);
    /* Outside /home, or with a short path, the app is bound under
     * /run/android-translation-layer by its own name (ATL names the app's
     * data after it). ATL reads past the start of a path shorter than 17
     * characters (std::out_of_range, and it ends): /home/a.apk would. */
    if (!exec && (strncmp(apk, "/home/", 6) != 0 || strlen(apk) < 32)) {
        const char *base = strrchr(apk, '/') + 1;
        char at[PATH_MAX];
        snprintf(at, sizeof at, "/run/android-translation-layer/%s", base);
        bind(apk, at);
        strcpy(apk, at);
    }

    zone(root);
    if (chroot(root) != 0)
        die("chroot");
    if (chdir(cwd) != 0 && chdir("/") != 0)
        die("chdir");

    /* The archive has no /tmp, and gdk-pixbuf puts there the images it gets
     * as bytes (BitmapFactory's JPEGs): without it none was decoded. */
    if (mkdir("/tmp", 01777) == 0)
        chmod("/tmp", 01777);

    /* ATL keeps the apps' data in ANDROID_APP_DATA_DIR, by default
     * ~/.local/share/android_translation_layer, which it makes without the
     * folders above it: on a new system ~/.local/share is not there yet. */
    const char *home = getenv("HOME");
    if (!home || !*home) {
        home = "/home";
        setenv("HOME", home, 1);
    }
    const char *data = getenv("ANDROID_APP_DATA_DIR");
    char dflt[PATH_MAX];
    if (!data || !*data) {
        snprintf(dflt, sizeof dflt, "%s/.local/share/android_translation_layer", home);
        data = dflt;
    }
    folders(data);

    /* justOS draws the window's frame: without this ATL adds a GTK header
     * bar of its own inside it (GTK 4 ignores server-side decorations). */
    setenv("ATL_DISABLE_WINDOW_DECORATIONS", "1", 0);
    // gdk-pixbuf decodes images through glycin, which runs each loader in a
    // bwrap sandbox with a seccomp filter; there the loaders died and every
    // drawable came back empty (GDK_IS_PIXBUF assertions, then apps crashing
    // on "needs a valid src"). The app is already confined to this chroot.
    setenv("GLYCIN_DISABLE_SANDBOX", "1", 0);
    /* GLib picks its systemd network monitor, which without systemd's
     * /run/systemd/netif always says offline (F-Droid, NewPipe); the
     * netlink one reads the routes. */
    setenv("GIO_USE_NETWORK_MONITOR", "netlink", 0);

    /* libcore finds the time zones (tzdata) under $ANDROID_DATA. ART itself
     * ignores ANDROID_DATA here, while ANDROID_ROOT would move its dex2oat
     * and boot image (apps then crashed). */
    setenv("ANDROID_DATA", "/usr/share/android", 0);
    /* GSK's GL renderer draws big glyphs (a clock's digits) as white
     * boxes; cairo draws them right. */
    setenv("GSK_RENDERER", "cairo", 0);

    /* ATL's own options come after the app. */
    char **args = calloc(argc + 2, sizeof *args);
    int n = 0;
    args[n++] = "android-translation-layer";
    args[n++] = apk;
    for (int k = i + 1; k < argc; k++)
        args[n++] = argv[k];
    args[n] = NULL;
    setenv("PATH", "/usr/local/bin:/usr/bin:/bin", 1);
    /* ART's libraries are in /usr/lib/art: ATL finds them by its own
     * RUNPATH, dex2oat (which ATL starts to compile the boot image, once,
     * into ~/.cache/art) only by the library path. */
    const char *lib = getenv("LD_LIBRARY_PATH");
    char libs[PATH_MAX];
    snprintf(libs, sizeof libs, "/usr/lib/art%s%s", lib && *lib ? ":" : "", lib && *lib ? lib : "");
    setenv("LD_LIBRARY_PATH", libs, 1);
    if (exec) {
        execv(apk, argv + i);
        die(apk);
    }
    /* Fixes to ATL's EGL glue (atl/atl-preload.c), when the tree has them. */
    if (access("/usr/lib/libatl_preload.so", R_OK) == 0) {
        const char *pre = getenv("LD_PRELOAD");
        char pres[PATH_MAX];
        snprintf(pres, sizeof pres, "/usr/lib/libatl_preload.so%s%s", pre && *pre ? ":" : "", pre && *pre ? pre : "");
        setenv("LD_PRELOAD", pres, 1);
    }
    execv("/usr/bin/android-translation-layer", args);
    die("/usr/bin/android-translation-layer");
}
