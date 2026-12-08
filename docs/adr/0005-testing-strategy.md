# ADR 0005: Testing strategy

Date: 2026-12-07. Status: accepted.

## Context

The owner checks results only at the end of milestones (ground rules,
"Roles"). Everything else needs automated checks that run locally, without
network (requirement 9). There is no reference implementation to compare
sat's output with automatically (requirement 12). sat is a GUI program,
and its most important input (program output on a PTY) is large and
varied.

## Decision

- **Layers.** Unit tests in each module; terminal tests that feed
  recorded PTY byte streams into `sat-term` and check screen text and
  events; session tests with a real `bash` on a PTY and a fixed
  environment; GUI tests that run sat on a virtual display with a private
  D-Bus session. The test harness starts the display server and the bus
  itself and clears `DISPLAY`, `WAYLAND_DISPLAY` and
  `DBUS_SESSION_BUS_ADDRESS`, so that tests never open windows on the
  owner's session.
- **Display backend.** Xvfb is installed and works now (it uses GDK's X11
  backend). sat's platform is Wayland, so the M1 survey checks a headless
  Wayland compositor too, and a new ADR decides. Behaviour that the chosen
  backend cannot show (for example fractional scaling or input methods)
  becomes an **owner check** in the works list.
- **Determinism.** GTK uses its software renderer in GUI tests. Tests use
  a fixed set of fonts (their own fontconfig file) and an explicit sat
  config, so that screenshots do not depend on the machine.
- **Automation API.** sat exports a D-Bus interface,
  `net.senko.Sat.Automation`, only when it starts with `--automation`.
  GUI tests use it to create projects and shells, send input, read screen
  text and tab states, and take screenshots. D-Bus fits GNOME and the
  session bus already exists. The method list is decided in M1 (new ADR).
- **Fixtures.** Output of real programs is recorded once into
  `fixtures/pty/` (with a small recording tool, from M1) and replayed in
  tests. Programs that need the network (Claude Code) are never run in
  tests.
- **Golden outputs.** Expected screen text and screenshots are files in
  the repository. The owner confirms each new screenshot once.
- **Hostile inputs.** A set of malformed byte streams, config files and
  state files (`fixtures/hostile/`, from M1). None may cause a panic.
- **Works lists.** Each milestone ends with an exit test that checks each
  works-list item automatically, except the items marked **owner check**.

## Consequences

- The automation interface is part of the product, with the same quality
  rules as the rest of the code. It is off by default, so that other
  programs on the session bus cannot send input to the owner's shells.
- GUI tests need a virtual display server (Xvfb now) and `dbus-daemon`.
  They run in `just check` like the other tests.
- Screenshots from the software renderer can differ from what the GPU
  renderer shows. Measurement tasks also check the GPU renderer when a
  rendering feature lands, without opening windows on the owner's
  session (the method is decided in M1).

## Addendum (2026-12-08): status at the end of M1

The points that this ADR left to M1 are decided: the display backend of
the GUI tests is Xvfb (ADR 0008), the automation methods are in ADR 0009
and the introspection XML in `crates/sat/src/automation.rs`, and the
fixture recorder is `sat-record` (docs/testing.md). The GPU path is an
owner check (ADR 0008). Hostile state files come with the saved state in
M2.
