<div align="center">

<img src="docs/brand/justos-banner.png" alt="justOS" width="100%">

<h3>A desktop operating system for x86-64 PCs, written from scratch in Rust.</h3>

<p>Its own boot loader, kernel, file system, drivers and interface:<br>
and on top of them, Firefox, Linux programs and Windows programs.</p>

<p><b>Made by two 16-year-old students</b>, with the help of AI agents.</p>

[![Build](https://img.shields.io/github/actions/workflow/status/justapps-it/justOS/build.yml?branch=main&label=build&style=flat-square)](https://github.com/justapps-it/justOS/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/justapps-it/justOS?style=flat-square&color=2f6fed)](https://github.com/justapps-it/justOS/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/justapps-it/justOS/total?style=flat-square&color=2f6fed)](https://github.com/justapps-it/justOS/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-171615?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/written%20in-Rust-171615?style=flat-square&logo=rust)](https://www.rust-lang.org)
[![Website](https://img.shields.io/badge/web-justos.dev-171615?style=flat-square)](https://justos.dev)

<img src="docs/screenshots/demo.gif" alt="justOS booting in QEMU: the setup assistant, the desktop, a justScript program in the Terminal, the control center and Firefox" width="820">

<br><br>

**[Try it](#-try-it)** ·
**[Tour](#-a-tour)** ·
**[Features](#-features)** ·
**[Status](#-project-status)** ·
**[Build](#-build-from-source)** ·
**[Docs](#-documentation)** ·
**[Roadmap](docs/roadmap.md)**

</div>

<br>

> **Try it in one line.** You need [QEMU](https://www.qemu.org/download/). The 96 MB live CD runs in memory; [the full image](#-try-it) also has Firefox and Wine.
>
> ```sh
> curl -LO https://github.com/justapps-it/justOS/releases/latest/download/justos.iso && qemu-system-x86_64 -m 2G -cdrom justos.iso
> ```

## ✦ Who makes it

justOS is made by **two 16-year-old students** from Italy. We build it with the
help of AI coding agents, and we say so openly. That didn't make it simple:
an operating system from scratch is a lot of hard problems, from page tables
and interrupts to file systems, drivers and Wine. Steering the agents,
checking their work, finding out why something breaks on real hardware and
deciding how the system should work took a lot of time and a lot of study on
our part: we had to learn how a computer works from the ground up to get
here.

The design is ours too, and it was made **entirely by hand in Figma**: every
screen, component and icon. It isn't locked inside justOS: the same
components are available to everyone in [just UI](https://github.com/justapps-it/justUi),
so you can use them in your own apps.

## ✦ What is justOS

justOS is a complete desktop operating system: you turn on the PC and it is
the only thing that runs. **Everything from the first instruction is new
code**: the BIOS and UEFI loaders, a 64-bit multiprocessor kernel, the JustFS
file system, the drivers, the window system and every app. It contains no code
from Linux, BSD or Windows. The system also uses no third-party crates: only
the Rust compiler with `core` and `alloc`.

A from-scratch system is usually a demo. justOS is meant for everyday use, so
it ships with a **Linux compatibility layer** and its own **Wayland
compositor** (a user-space program the kernel restarts if it fails). Debian's Firefox ESR comes preinstalled, and GTK programs,
LibreOffice, GIMP and Blender install from the Store. **Wine 10** opens
Windows `.exe` and `.msi` files with a double click: Microsoft 365's Word and
Excel run.

The interface is designed like a phone's: one **dynamic bar** at the bottom
changes shape to become the dock, the search, the control center, a
notification, the music player or a ringing alarm. Everything is drawn with
[just UI](https://github.com/justapps-it/justUi), in a dark or light theme.

<table>
<tr>
<td width="33%" valign="top">

**🦀 From scratch**<br>
~200,000 lines of Rust and under 1,000 of assembly. 33 drivers loaded on demand, 25 in-house libraries, zero dependencies.

</td>
<td width="33%" valign="top">

**🧩 Runs real software**<br>
Firefox, GTK 3 and Debian `.deb` packages; Windows programs through Wine; Android apps; and [justScript](https://github.com/justapps-it/justScript) apps with no compile step.

</td>
<td width="33%" valign="top">

**📱 Feels like a phone**<br>
Permissions asked on first use, A/B updates that roll back by themselves, a pairing app for Android phones, and the dynamic bar.

</td>
</tr>
</table>

<br>

<div align="center">
<img src="docs/screenshots/readme/desktop.jpg" alt="The justOS desktop: greeting, calendar and system widgets on the left, the clock at the top, the dock at the bottom over a Dolomites wallpaper" width="100%">
<sub>The desktop: widgets on the left, the clock at the top, and the bar at the bottom, here in its dock shape.</sub>
</div>

## ✦ A tour

### One bar, many shapes

At rest the bar is the **dock**. It turns into a **search field** when you
type, and grows into the **control center** when you click it. When a song is
playing, a **music capsule** splits off beside it. A **notification** comes out
as a small pill; an **alarm** rings inside the bar, with *Snooze* and *Stop*.
On the **lock screen** the bar holds your name and the next event. It also
shows permission requests, downloads from the Store and the first-time setup
of Windows programs, a file going to or coming from your phone through Link,
and what you are dragging. Every change is an animation on springs: the capsule and
the notification come out of the dock like drops of water.

<div align="center">
<img src="docs/screenshots/readme/bar-states.jpg" alt="Five shapes of the bar: the dock, the search field, the dock with the music capsule beside it, a ringing alarm with Snooze and Stop, and the lock screen bar" width="80%">
</div>

<table>
<tr>
<td width="50%"><img src="docs/screenshots/readme/control-center.jpg" alt="The control center: Wi-Fi, Bluetooth, Do Not Disturb, volume and brightness sliders, the music player, Lock, Restart and Shut Down" width="100%"><br><sub><b>Control center.</b> Click the bar's status pill: Wi-Fi, Bluetooth, volume, brightness, music, power, and a <i>Notifications</i> tab.</sub></td>
<td width="50%"><img src="docs/screenshots/readme/search.jpg" alt="The search: typing No finds the Notes app, settings and files" width="100%"><br><sub><b>Search everything.</b> Ctrl+Space or Just+Space finds apps, settings and files, including the text inside them, and does calculations.</sub></td>
</tr>
</table>

### Dark and light

Choose *Dark*, *Light* or *Automatic* (light from 7:00 to 19:00) in
**Settings → Appearance**. The theme applies to every window and menu,
including Store programs and justScript apps.

<table>
<tr>
<td width="50%"><img src="docs/screenshots/readme/split-view.jpg" alt="Files and Notes side by side in the dark theme" width="100%"><br><sub>Dark: Files and Notes, snapped side by side with Just+← and Just+→.</sub></td>
<td width="50%"><img src="docs/screenshots/readme/split-view-light.jpg" alt="Settings (Appearance) and Files side by side in the light theme" width="100%"><br><sub>Light: Settings → Appearance and Files.</sub></td>
</tr>
<tr>
<td><img src="docs/screenshots/readme/store-light.jpg" alt="The Store in the light theme" width="100%"><br><sub>The Store, light.</sub></td>
<td><img src="docs/screenshots/readme/calendar-light.jpg" alt="Calendar in the light theme, month view" width="100%"><br><sub>Calendar, light.</sub></td>
</tr>
</table>

### Made for the keyboard

Every window has **menus in its title bar**, as on a Mac (F10 opens the first
one). Window shortcuts use the **Just key**, the key with the Windows logo.
**Hold it** and a panel lists every shortcut of the app in front.

<table>
<tr>
<td width="50%"><img src="docs/screenshots/readme/menus.jpg" alt="The Notes menu open in the title bar: New note, Pin to top, Delete note, each with its shortcut" width="100%"><br><sub>App menus in the title bar, with their shortcuts.</sub></td>
<td width="50%"><img src="docs/screenshots/readme/shortcuts.jpg" alt="The shortcuts panel over Notes: the app's own shortcuts on the left, window and system shortcuts on the right" width="100%"><br><sub>Hold Just: the app's shortcuts, the window's and the system's.</sub></td>
</tr>
</table>

| Keys | Action | | Keys | Action |
|---|---|---|---|---|
| **Just+Space** · **Ctrl+Space** | search and open | | **Just+W** | close the window |
| **Just+Tab** · **F3** | desktops and windows | | **Just+Q** | quit the app |
| **Alt+Tab** | next window | | **Just+M** | minimize to the dock |
| **Just+E** | Files | | **Just+F** · **F11** | full screen |
| **Just+,** | Settings | | **Just+← / →** | snap to half the screen |
| **Just+K** (or hold Just) | this list | | **Just+↑ / ↓** | maximize, restore |
| **Ctrl+Shift+L** | lock the screen | | **F10** | open the menus |
| **Print Screen** | screenshot to Pictures | | **Ctrl+Alt+U/I/J/K** | snap to a quarter |

**Coming from Windows?** Its shortcuts work the same way: Just+D shows the
desktop, Just+L locks, Just+V opens the clipboard history, Just+. the emoji
panel, Just+Shift+S the snipping tool, plus Alt+F4 and Ctrl+Shift+Esc. Search
finds apps by their Windows names too, and on first boot a notification opens
the guide *From Windows to justOS*.

### The apps

All the system apps share one design: a sidebar in its own glass panel, the
content beside it, and everything reachable from the keyboard.

<table>
<tr>
<td width="33%"><img src="docs/screenshots/readme/store.jpg" alt="The Store: categories, a featured app and app cards with their real icons and origin badges" width="100%"><br><sub><b>Store.</b> Games, justScript apps and real programs. A dot shows where an app comes from (Windows, Linux, Android).</sub></td>
<td width="33%"><img src="docs/screenshots/readme/store-app.jpg" alt="The GIMP page in the Store" width="100%"><br><sub><b>An app's page</b>, with version, origin, license and size.</sub></td>
<td width="33%"><img src="docs/screenshots/readme/settings.jpg" alt="Settings: General" width="100%"><br><sub><b>Settings</b>: network, appearance, display, sound, Bluetooth, keyboard, date and time, lock, privacy.</sub></td>
</tr>
<tr>
<td><img src="docs/screenshots/readme/activity.jpg" alt="Task Manager: processes grouped into apps, programs and system" width="100%"><br><sub><b>Task Manager</b>: processes, per-CPU graphs, memory, network and disk.</sub></td>
<td><img src="docs/screenshots/readme/terminal.jpg" alt="The Terminal running a justScript program" width="100%"><br><sub><b>Terminal</b>, with the shell's commands in the sidebar, running a justScript file.</sub></td>
<td><img src="docs/screenshots/readme/music.jpg" alt="Music: the library and the player" width="100%"><br><sub><b>Music</b>: library, favorites, shuffle and repeat, keyboard controls.</sub></td>
</tr>
<tr>
<td><img src="docs/screenshots/readme/calendar.jpg" alt="Calendar, month view" width="100%"><br><sub><b>Calendar</b>: month and week views, timed and all-day events.</sub></td>
<td><img src="docs/screenshots/readme/photos.jpg" alt="Photos: a grid of pictures" width="100%"><br><sub><b>Photos</b>: albums, three grid sizes; PNG, JPEG and GIF.</sub></td>
<td><img src="docs/screenshots/readme/clock.jpg" alt="Clock: world clock with four cities" width="100%"><br><sub><b>Clock</b>: world clock, alarms that ring even when it is closed, stopwatch, timer.</sub></td>
</tr>
<tr>
<td><img src="docs/screenshots/readme/notes-light.jpg" alt="Notes in the light theme" width="100%"><br><sub><b>Notes</b>: pinned notes, notes grouped by day, full-text search.</sub></td>
<td><img src="docs/screenshots/readme/overview.jpg" alt="The overview: every open window and the virtual desktops" width="100%"><br><sub><b>Overview</b> (F3): every window, and the virtual desktops at the top.</sub></td>
<td><img src="docs/screenshots/readme/lock.jpg" alt="The lock screen: a large clock and the bar with the user's name" width="100%"><br><sub><b>Lock screen</b>: press any key and type the PIN or password.</sub></td>
</tr>
</table>

**Files** has a **quick look**, as on a Mac: press Space on a file to see the
picture, the first lines of the text, or its kind, size and date; the arrows
move to the next file and Enter opens it. *Open with* in the right-click menu
picks another app for one time, and **Settings → Default apps** chooses which
app opens pictures and web pages.

Also included: **Paint**, **Sound Recorder**, **Camera** (USB webcams), **Disk
Management**, the **Snipping Tool**, Text Editor, Reminders, Calculator,
Preview, System Info, Trash, and **Just Chords**, a guitar-chords app written
in justScript.

### The programs you already use

<table>
<tr>
<td width="50%"><img src="docs/screenshots/readme/app-firefox.jpg" alt="Firefox ESR in a justOS window" width="100%"><br><sub><b>Firefox ESR</b>, the default browser, with audio and the Italian dictionary.</sub></td>
<td width="50%"><img src="docs/screenshots/readme/app-libreoffice.jpg" alt="LibreOffice Start Center" width="100%"><br><sub><b>LibreOffice</b>, installed from the Store with its Debian dependencies.</sub></td>
</tr>
<tr>
<td><img src="docs/screenshots/readme/app-gimp.jpg" alt="GIMP 3 welcome dialog" width="100%"><br><sub><b>GIMP 3</b>, a GTK program, with the justOS theme.</sub></td>
<td><img src="docs/screenshots/readme/app-blender.jpg" alt="Blender 5.2 with the default cube" width="100%"><br><sub><b>Blender 5.2</b> from blender.org, rendered by the CPU (Mesa llvmpipe).</sub></td>
</tr>
<tr>
<td><img src="docs/screenshots/readme/app-excel.jpg" alt="Microsoft Excel with an empty workbook" width="100%"><br><sub><b>Microsoft Excel</b> from Microsoft 365, installed with Microsoft's own installer and run by Wine.</sub></td>
<td></td>
</tr>
</table>

### First boot

A guided setup in nine steps: language and keyboard, network, account, device
name, date and time, privacy, wallpaper.

<table>
<tr>
<td width="25%"><img src="docs/screenshots/readme/setup-welcome.jpg" alt="Setup: welcome" width="100%"></td>
<td width="25%"><img src="docs/screenshots/readme/setup-keyboard.jpg" alt="Setup: choosing the keyboard" width="100%"></td>
<td width="25%"><img src="docs/screenshots/readme/setup-wallpaper.jpg" alt="Setup: choosing the wallpaper" width="100%"></td>
<td width="25%"><img src="docs/screenshots/readme/setup-done.jpg" alt="Setup: all done" width="100%"></td>
</tr>
</table>

## ✦ Features

<details open>
<summary><b>System</b></summary>
<br>

| | |
|---|---|
| **Boot** | JustBoot, written from scratch for BIOS (MBR and a second stage in assembly) and UEFI (an EFI application in Rust). One image boots from a USB stick, a hard disk or a CD. **Secure Boot** works through a shim signed by Microsoft: the justOS key is enrolled once in MokManager, and the loader, kernel and boot drivers are signed. |
| **Kernel** | 64-bit, multiprocessor, with a preemptive scheduler (tested with up to 16 CPUs). ACPI with its own AML interpreter for battery, temperatures, the power button and sleep (S3, or s2idle on laptops without it). |
| **Storage** | JustFS for the system. FAT12/16/32, exFAT and NTFS read and written; on NTFS compressed files stay compressed, sparse files sparse, and files with many names or many pieces (attribute lists) are written too; only encrypted files stay read only. IDE, SATA (AHCI), NVMe, virtio, USB sticks and SD cards. |
| **Drivers** | 33 packaged drivers (`.jdp`), loaded according to the hardware found: USB (UHCI, OHCI, EHCI, xHCI, with isochronous transfers), USB webcams (UVC), Intel, Realtek, AMD and virtio network cards, HD Audio and AC'97, I²C touchpads with Windows-style gestures, touch screens (USB, I²C and virtio), Wi-Fi (WPA2/WPA3, mixed WPA/WPA2, WPA2/WPA3-Enterprise with PEAP and TTLS; Intel AX200–AX211, Realtek RTL8852BE), Bluetooth keyboards, mice and A2DP headphones. |
| **Updates** | A/B, like on a phone: **Settings → Updates** looks for, downloads and installs the new version into the other system slot, which boots on trial; if it fails, the PC goes back to the old one. Store apps update from a signed index. |
| **Installation** | From the USB stick or the CD: on the whole disk, or **alongside Windows** in the free space without erasing anything (UEFI). *Logo → Restart into Windows* goes back with one click. |
| **Security** | Apps run in a sandbox and get no permissions by default. The first time an app needs a folder, the network, the camera, the microphone or notifications, a popup asks: *Allow*, *Only this time*, *Don't allow*. The same applies to Firefox and to Linux and Windows programs. Salted passwords or a 4–8 digit PIN, and automatic lock. |
| **Memory** | Made for PCs with little RAM: about 60 MiB right after boot. The disk cache is given back when programs need memory, Firefox is tuned to use less, and Wine sets itself up in 335 MiB. |

</details>

<details open>
<summary><b>Desktop</b></summary>
<br>

| | |
|---|---|
| **Dynamic bar** | Dock, search, control center, notifications, music capsule, alarm, permissions, downloads, power menu and lock screen in one bar, animated on springs. |
| **Windows** | Dark or light glass, menus in the title bar, eight resize handles, snapping to halves and quarters, genie minimize, full screen with the bar hidden, virtual desktops, an overview of every window. |
| **Desktop** | Nine widgets (greeting, calendar, events, reminders, notes, music, system, battery, storage) in three sizes, free to move; launchpad folders can be dragged onto the desktop. Chips at the top for USB sticks, low battery, updates and Bluetooth devices. |
| **Launchpad** | Apps grouped in folders like the iPhone's App Library, plus search over apps, settings, files and file contents, with calculations. |
| **Look** | [just UI](https://github.com/justapps-it/justUi): glass panels, pill buttons, [Lucide](https://lucide.dev) symbols, the Allo typeface and app icons from the Ticly Sequoia theme. GTK programs get the same theme. 2× HiDPI and multiple monitors. |
| **Keyboard** | Shortcuts with the Just key and Windows' own, a shortcut panel for each app, F10 for the menus, full keyboard control in Settings and the Store. Emoji panel (Just+.) and clipboard history (Just+V). |
| **Touch** | On a touch screen a finger moves and clicks, a long press is the right click, and touching a text field opens the on-screen keyboard. |
| **Accessibility** | High contrast, a larger interface, a magnifier that follows the pointer (2×, 3×, 4×) and an on-screen keyboard that floats over the windows. |

</details>

<details open>
<summary><b>Programs</b></summary>
<br>

| | |
|---|---|
| **Linux** | Static and dynamic ELF programs with Debian's glibc, GTK 3, Wayland windows, sound and microphone, in Italian. A `.deb` installs with a double click, together with any missing dependencies, downloaded from the Debian archive and checked against its signature; `deb get <name>` installs by name. Programs with a `.desktop` file appear among the apps. |
| **Firefox** | Firefox ESR is the default browser. It presents itself to websites as Firefox for Windows, so they offer Windows downloads, and those run. |
| **Windows** | Double-clicking an `.exe`, `.msi` or `.bat` starts it with Wine 10, 64-bit and 32-bit, in justOS windows and with sound. OpenGL, Direct3D 9–12 and Vulkan are rendered by the CPU; .NET runs with Wine Mono and HTML with Wine Gecko. |
| **justScript** | [justScript](https://github.com/justapps-it/justScript) programs (`.as`) start with a double click or from the Terminal, with no compile step. A program with a view gets a just UI window, menus and the theme; with a sidebar it looks like a system app. It can use HTTP and HTTPS once it has the network permission. |
| **Android** | *App Android* in the Store installs the Android Translation Layer; an `.apk` then opens in a window. Without it, simple apps (screens from XML layouts, strings and colours from their resources) run in justOS's own Dalvik interpreter. Tested: F-Droid, NewPipe, KeePassDX, VLC, Thunderbird, Catima, Fossify's apps and Organic Maps (its world map drawn with OpenGL ES, with zoom, pan and menus). Not yet: the camera and Google Play services. |
| **Store** | Games, justScript apps, and programs installed from Debian with one click: LibreOffice, GIMP, Inkscape, Thunderbird, Gnumeric, Xournal++, FileZilla, Remmina and more, plus Blender from blender.org and command-line tools such as ripgrep, fd and bat. Filter by origin, install from the keyboard. |
| **Phone** | **Link** (JustOS Connect): the Android app pairs with a six-digit code and then sends and receives files, shows and controls the computer's screen, works as a trackpad and keyboard, and brings notifications, battery and clipboard to the desktop. Encrypted, on the home network. |
| **Writing programs** | Native programs in Rust talk to the kernel through `justdk` and open windows with `justui` (menus, theme, events). See [docs/programmi.md](docs/programmi.md). |

</details>

## ✦ Try it

**Download.** The [latest release](https://github.com/justapps-it/justOS/releases/latest) has two files:

| File | What it is | Use it for |
|---|---|---|
| `justos-img.zip` | the disk image, with Firefox and Wine | a USB stick or a virtual machine |
| `justos.iso` | the 96 MB live CD, without Firefox and Wine; runs in memory | a quick look |

**In a virtual machine.** Unzip `justos.img` and boot it, with at least 2 GB of
memory:

```sh
qemu-system-x86_64 -m 2G -drive file=justos.img,format=raw -smp 2
```

**On a USB stick.** Write the image to a stick of at least 8 GB with
balenaEtcher, Rufus (DD mode) or `dd`. It boots with BIOS and with UEFI, also
with Secure Boot on: the first time, MokManager opens and you enroll
`JUSTOS/JUSTOS.CER` from the stick ("Enroll key from disk", see
[docs/avvio-sicuro.md](docs/avvio-sicuro.md)).

**On your PC's disk.** From the stick or the CD, justOS offers to install
itself. The installer shows what each disk contains ("contains Windows (NTFS)")
and never offers the disk it is running from.

- **Alongside Windows**, the recommended option. You need at least 8 GB of
  unpartitioned space (in Windows: *Disk Management → Shrink Volume*) and a
  PC that boots in UEFI mode. justOS goes into its own partition, Windows is
  not touched, and justOS is added to the firmware boot menu (F12, F11 or Esc
  at power-on).
- **On the whole disk**: this erases **everything on it**. It works only
  after you tick *I understand, erase this disk*.

> [!NOTE]
> Many drivers are written from chip documentation and tested in QEMU, not yet
> on much real hardware. On real graphics cards the screen stays at the
> resolution chosen by the firmware. If you try justOS on a real PC, tell us
> how it went in an [issue](https://github.com/justapps-it/justOS/issues).

The **Terminal** has a shell: `help` lists the commands. `dev` and `drv` show
devices and drivers, `install <name>` installs from the Store, `sysupdate`
manages the two system slots and `install-system list` lists the disks.

## ✦ Project status

An honest account of what works and what doesn't yet.

| Area | Status | Notes |
|---|:---:|---|
| BIOS and UEFI boot, Secure Boot, multiprocessor kernel, JustFS | ✅ Works | Tested in QEMU and OVMF; up to 16 processors. |
| Desktop and system apps | ✅ Works | Dynamic bar, widgets, virtual desktops, dark and light theme, HiDPI. |
| USB sticks, memory cards, Windows disks | ✅ Works | FAT, exFAT and NTFS read and written; `fsck` and ntfs-3g find nothing wrong in what justOS writes. A Windows disk left hibernated ("fast startup") stays read only. |
| Firefox ESR and Linux programs | ✅ Works | glibc, GTK 3, Wayland, sound and microphone. No X11 and no Widevine DRM; WebGL is rendered by the CPU. |
| A/B system updates | ✅ Works | `make test-update`, including rollback. |
| Installation on the internal disk | ✅ Works | Whole disk or alongside Windows (UEFI); tested in QEMU, not yet on real hardware. |
| Time zones, static IP address | ✅ Works | Daylight saving time, network time, static IP in Settings → Network. |
| Phone (Link) | ✅ Works | Tested against a simulated phone; the Android app is not yet tested on a real phone. |
| Windows programs | 🟡 Partly | Microsoft 365 installs with Microsoft's installer; Word and Excel open and work; PowerPoint is not verified yet. 7-Zip, PuTTY and Notepad++ work, installers included. AutoCAD 2027: the installer reaches Autodesk's licensing service but doesn't finish yet. Recent 3D games are slow (no GPU). No guarantee for any given program. |
| Real hardware | 🟡 Partly | Many drivers are tested only in QEMU; details in [docs/driver.md](docs/driver.md#hardware-supportato). |
| Bluetooth | 🟡 Partly | Keyboards, mice and A2DP audio with pairing, tested on an emulated controller. |
| Touch screens | 🟡 Partly | Tested with QEMU's virtio touch screen; USB and I²C touch screens not yet on real hardware. |
| USB webcams | 🔵 In progress | The UVC driver (YUY2, NV12, MJPEG) and xHCI isochronous transfers are written; QEMU has no webcam to test them with. |
| Multiple monitors | 🟡 Partly | With virtio-gpu at the same resolution; one monitor on real graphics cards. |
| Wi-Fi | 🔵 In progress | WPA2/WPA3, mixed WPA/WPA2 and Enterprise (802.1X: PEAP, TTLS, eduroam-style) tested with simulated access points and a RADIUS server; Intel and Realtek drivers not yet tried on a real card. |
| Android apps | 🔵 In progress | Through the Android Translation Layer: many open-source apps work, OpenGL ES ones (Organic Maps) included; no camera or Google Play services yet. A Dalvik interpreter for simple apps. |
| Graphics acceleration | ⚪ Not yet | The desktop and 3D are rendered by the CPU. |
| macOS apps | ⚪ No | `.pkg` files open, Mach-O programs don't run. |

Linux and Windows programs run as system programs, outside the app sandbox.
What's missing, and in what order it will come, is in the
[roadmap](docs/roadmap.md).

## ✦ Architecture

```mermaid
flowchart TB
    subgraph apps["Programs"]
        direction LR
        native["justOS apps<br/><sub>Rust · justScript</sub>"]
        linux["Firefox · Linux programs<br/><sub>ELF · glibc · GTK 3</sub>"]
        win["Windows programs<br/><sub>Wine 10</sub>"]
    end
    compat["Linux layer<br/><sub>syscalls · sockets · Wayland bridge · binder</sub>"]
    kernel["Kernel · Rust, 64-bit<br/><sub>memory · scheduler · ACPI/AML · network · window system · sandbox</sub>"]
    drivers["Drivers (.jdp)<br/><sub>loaded on demand</sub>"]
    fs["JustFS · FAT · exFAT · NTFS<br/><sub>volumes sys:, ram:, …</sub>"]
    boot["JustBoot<br/><sub>BIOS (MBR + assembly) · UEFI (Rust)</sub>"]
    native --> kernel
    linux --> compat
    win --> compat
    compat --> kernel
    kernel --> drivers
    kernel --> fs
    boot --> kernel
```

<details>
<summary><b>Repository layout</b></summary>
<br>

| Path | Contents |
|---|---|
| `boot/bios/`, `boot/uefi/` | JustBoot for BIOS and for UEFI |
| `system/kernel/` | the kernel, with the window system and desktop (`src/gui`) and the Linux layer |
| `system/drivers/` | the drivers, one per folder, each with its `driver.manifest` |
| `system/apps/` | programs: `winrun` (simple Windows programs), `dalvik` (Java and Android), `justscript` (justScript programs) and more |
| `system/store/` | the Store's own apps, with icon and listing |
| `system/libs/` | the libraries: driver ABI, programs, windows (`justui`), drawing, images, JustFS, FAT, NTFS, USB, virtio, TLS, Wi-Fi, Dalvik |
| `tools/justtool/` | host tool: builds packages, images and CDs; reads and writes JustFS volumes |
| `tools/assets/` | generators for fonts, icons, wallpapers, sounds and the banner |
| `rootfs/` | the files of the system volume |
| `scripts/` | the automated tests in QEMU |
| `docs/` | the documentation (in Italian) |

</details>

## ✦ Build from source

**Requirements.** Stable Rust (`rustup` installs the right version and targets
from `rust-toolchain.toml`), `nasm`, `qemu-system-x86_64`, and OVMF for UEFI.
`make test-compat` also uses `musl-gcc` and MinGW-w64 gcc if present. The
first `make` downloads about 380 MiB of Debian packages (cached in
`build/debcache`).

```sh
git clone https://github.com/justapps-it/justOS.git
cd justOS
make            # build/justos.img for BIOS and UEFI, with Firefox and Wine
make run        # boot it in QEMU
```

```sh
make WINE=0          # without Wine: 1 GiB instead of 5 GiB
make iso             # the live CD (no Firefox and Wine, runs in memory)
make run-uefi        # UEFI in QEMU (also run-q35, run-nvme, run-iso)
make run MEMORY=2G   # more memory (default 1 GiB; Wine is tested with 2 GiB)
make SIZE=8G         # another image size
```

The 5 GiB image is a sparse file: it takes about 1.8 GiB on disk.

<details>
<summary><b>Tests</b></summary>
<br>

Every test boots justOS in QEMU, headless:

```sh
make check            # the libraries and the host tool
make test             # a scripted shell session (also test-uefi, test-iso)
make test-drivers     # one boot per disk, network card, USB controller and SD reader
make test-audio       # sounds on every emulated sound card
make test-display     # resolution changes on every emulated graphics card
make test-acpi        # power button, battery, sleep and wake-up
make test-update      # update into the other slot, trial, confirmation, rollback
make test-install     # installation on SATA, NVMe and virtio disks, from disk, USB and CD
make test-secureboot  # Secure Boot in OVMF: shim, MOK enrollment, signed and unsigned systems
make test-compat      # Linux, Windows, Java and Android programs
make test-linux       # the Linux layer: processes, signals, sockets, binder
make test-wayland     # the Wayland compositor
make test-gtk         # a GTK 3 program with the justOS theme
make shots            # drives the interface and saves screenshots
```

The tests build and boot an image without Wine (`build/justos-test.img`), or
the one given with `IMAGE=`. On GitHub, the [Build](.github/workflows/build.yml)
workflow runs `make check` and builds the image and the CD on every push, and
[GUI test](.github/workflows/gui-test.yml) drives the desktop with
[`scripts/gui-shots.py`](scripts/gui-shots.py) and keeps the screenshots.

</details>

## ✦ Documentation

| Document | Contents |
|---|---|
| [architettura.md](docs/architettura.md) | boot, memory, kernel, JustFS, A/B updates, installation |
| [gui.md](docs/gui.md) | desktop, the bar, windows, menus, themes, shortcuts, apps |
| [compat.md](docs/compat.md) | Linux, Windows (Wine), Java and Android programs |
| [programmi.md](docs/programmi.md) | writing programs for justOS: system calls, windows, menus |
| [driver.md](docs/driver.md) | the driver format and supported hardware |
| [connect.md](docs/connect.md) | Link: the Android phone and the protocol |
| [avvio-sicuro.md](docs/avvio-sicuro.md) | Secure Boot: shim, the key to enroll, signed kernels |
| [roadmap.md](docs/roadmap.md) | what's there, what's missing, in what order |

The documents in `docs/` are in Italian. Each release's notes are on the
[releases](https://github.com/justapps-it/justOS/releases) page.

## ✦ Contributing

Bug reports, hardware reports and ideas are welcome: open an
[issue](https://github.com/justapps-it/justOS/issues) or a pull request.
Before sending a change, run `make check` and, if you touch the kernel or the
drivers, the tests that cover it (`make test`, `make test-drivers`,
`make test-compat`). The [roadmap](docs/roadmap.md) shows what is needed most.

**Sister projects:** [just UI](https://github.com/justapps-it/justUi), the
design system · [justScript](https://github.com/justapps-it/justScript), the
language of the Just Apps.

## ✦ License

Copyright (C) 2026 Matthias Peterlini <https://matthiaspeterlini.tech>\
Copyright (C) 2026 Andrea Di Giorgi <https://andreadigiorgi.tech>

justOS is free software: you can redistribute it and/or modify it under the
terms of the GNU General Public License, version 3 or (at your option) any
later version (GPL-3.0-or-later). It is distributed in the hope that it will
be useful, but WITHOUT ANY WARRANTY. The full text is in [LICENSE](LICENSE).

**Third-party assets.** The Allo and DejaVu Sans Mono fonts and the Noto Color Emoji pictures are
under the SIL OFL (`system/kernel/assets/LICENSES.md`). The symbols are
[Lucide](https://lucide.dev) (ISC license, in the same file). The wallpaper photos are from Unsplash,
with the authors in `rootfs/system/gui/wallpapers/CREDITS.txt`. The Store's
icons for Linux apps come from their own packages, with sources and licenses in
`rootfs/system/store-icons/README.md`.
