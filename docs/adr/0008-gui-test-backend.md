# ADR 0008: GUI tests on Xvfb; the Wayland and GPU path is an owner check

Date: 2026-12-08. Status: accepted.

## Context

ADR 0005 left the display backend for GUI tests open: Xvfb, or a headless
Wayland compositor, because sat's platform is Wayland. The M1 survey
tried both on the development machine (Debian 13, GNOME 48, NVIDIA):

- **Xvfb** (installed): starts fast, is fully isolated, uses GDK's X11
  backend and software rendering (Mesa llvmpipe for GL, or cairo). It can
  test integer scaling (`GDK_SCALE=2`) and the primary selection.
- **Headless gnome-shell** (`gnome-shell --headless --wayland --no-x11
  --virtual-monitor`): works with private XDG directories, a private
  session bus and in-memory GSettings, and gives Wayland with the NVIDIA
  GPU. But it contacts logind and GDM on the system bus for the owner's
  session, starts about 15 helper services, and takes about 2 s to start.
  Without the system bus it fails at startup.
- **weston** and **mutter** binaries are not installed.

The owner decided on 2026-12-08: behaviour that needs the real Wayland and
GPU path is an owner check at the end of a milestone; no system changes.

## Decision

- GUI tests run on Xvfb with a private D-Bus session. The test harness
  starts both, sets `GDK_BACKEND=x11`, and clears `WAYLAND_DISPLAY` and the
  owner's `DISPLAY` and `DBUS_SESSION_BUS_ADDRESS` for sat. It also sets
  private XDG directories and `GSETTINGS_BACKEND=memory`, so that tests
  never read or write the owner's settings.
- Golden screenshots use `GSK_RENDERER=cairo` (the most stable output
  across Mesa versions). Performance tests use `GSK_RENDERER=ngl`.
- Agents never start gnome-shell or another compositor.
- Works-list items that need Wayland or the GPU (GPU frame times,
  fractional scaling, input methods) are marked **owner check**.

## Consequences

- The automated tests check sat's logic and its software-rendered output,
  not the exact pixels on the owner's screen.
- If the owner later installs a compositor that runs headless and isolated
  (for example weston), a new ADR can move some owner checks into tests.
