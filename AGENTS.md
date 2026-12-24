# rahti-native Agent Guide

## Purpose

This repository is Rahti's **optional** native packaging: two crates that put
an existing Rahti web application inside a Windows or Android package. It is
deliberately not part of the framework workspace, and that separation is the
feature — a Rahti project that never installs this compiles, downloads and
resolves none of it.

Read `docs/native-packaging.md` before changing behaviour. It is the canonical
account and it also ships into scaffolded applications, so a rule stated there
is a rule users read.

When a problem crosses into the framework, PulsePoint or Rahti UI, read
`docs/agents/ecosystem.md`: where each sibling checkout is, who owns which
behaviour, the shell-to-framework startup contract, and a symptom table. It is
**development only** — a map of this machine's checkouts for agents and
maintainers, never shipped, never copied into the framework's docs or an
application, and never something a packaged application depends on. Where it
disagrees with `native-packaging.md` or the code, it is the one to correct.

## The two crates

- `crates/rahti-native/` — the platform-neutral runtime. Packaged paths, the
  loopback embedded server, the per-installation session key, the launch gate,
  the security headers, `rahti.native.json`, the capability allowlist, the
  `window.rahtiNative` bridge script.
- `crates/cargo-rahti-native/` — the CLI: `init`, `doctor`, `icon`, `dev`,
  `build`, `status`, `devices`, `emulator`, `screenshot`, `open`, `logs`,
  and the generated Tauri shell templates.

### Where things are in the CLI

| Module | What it owns |
| --- | --- |
| `args.rs` | Every command and flag. Hand-parsed; `main.rs` holds the `--help` text, which must list the same flags. |
| `init.rs`, `shell.rs` | `init`, and every generated file: `native/` templates, including its README and `.gitignore`. |
| `doctor.rs` | Prerequisite checks, `--json`, and where the SDK, NDK, JDK, `adb` and `cargo tauri` are found. |
| `run.rs` | `build`: the Android patches (with `launch_screen.rs`, `downloads.rs`, `cookies.rs`), signing, the build's environment, and copying packages to `native/packages/`. |
| `dev.rs` | The Android `dev`, and what both targets share: the framework's development server, `adb reverse`, the debug shell that opens it (built once, by fingerprint), `dev.json` by target, and the sessions in `status`. |
| `window.rs` | The Windows `dev`: the debug shell built with `cargo build`, the window started as its own process and known by pid and image name, and its `screenshot`, `open` and `logs`. |
| `progress.rs` | `build.json` and `build.log` while a build runs, the concurrent-build guard, `status`, and the piped child output. |
| `android_bridge.rs` | `RahtiBridge.kt` (toast, share, push token), the notification icon, and push's Gradle wiring. |
| `inspect.rs` | `screenshot`, `open` and `logs`: which target they mean, a device's screen as a PNG, the `dev` shell restarted on a page, and Android's log and crashes for the application. |
| `devices.rs` | `devices`, `emulator`, turning `--device` (serial, AVD or `emulator`) into a ready serial, and what a machine with no device is told. |
| `release_key.rs` | The machine's own Android release key, outside the project. |
| `icons.rs` | `icon`. |
| `schema.rs` | `rahti.native.schema.json`. |
| `project.rs` | Finding the project, and whether `src/app` has a page at a path. |

Tests live in `src/tests/`, one file per module.

## Non-Negotiable Conventions

1. **`rahti-native` has no Tauri dependency, and must not gain one.** That is
   what lets every one of its behaviours run in an ordinary `cargo test`. Tauri
   appears only in the shell this repository *generates*, never in what it
   compiles.
2. **`cargo-rahti-native` has no Tauri dependency either.** Packaging is
   delegated to `cargo tauri`, because the CLI has to match the `tauri` version
   in the application's own `native/Cargo.toml`, which the application owns and
   upgrades on its own schedule.
3. Nothing here installs anything. `doctor` names what is missing, why it is
   needed, and the command that supplies it; the person whose machine it is
   runs that command. No SDK download, no global toolchain change.
4. The embedded server binds `127.0.0.1` on the port of the last launch
   (`ports` in the data directory), or on one the OS assigns when that is
   taken, and there is no API to bind anything else. A packaged application on `0.0.0.0` is a
   signed-in session offered to the user's network. Its pages are served from
   the installation's own host, `app-<random>.localhost`
   (`rahti_native::installation_host`, generated at first launch, kept beside
   the session key and stable across launches so cookies are), never from
   `127.0.0.1`: a cookie belongs to a host, not a port, and `127.0.0.1` is
   every program's. `rahti_native::secure_at` refuses a request that names any
   other host, and `Referrer-Policy: no-referrer` keeps the name out of
   requests to other sites. The window stays on that
   one origin (scheme, host and port, compared as a parsed URL and never as
   text) and the bridge is granted to it alone: `capabilities/default.json`
   names no origin, and the shell grants its list through
   `rahti_native::page_capability` once the port is known. Another loopback
   port is another program. A page's request for a second window is denied
   before any request is made. A refused navigation is different on Windows:
   it keeps the page out of the window and away from the bridge, but WebView2
   has sent the request before the hook answers (measured against a release
   package), with whatever cookies belong to the host it names. That is why
   the pages have a host of their own; the hook does not keep a request off
   the wire, so never describe it that way.
5. Nothing writes into the installation directory. Data, config, cache, the
   database, uploads, logs and the session key resolve through `AppPaths`.
6. The session key is generated on the device at first launch and never
   bundled, never hardcoded, never regenerated per launch, and never written to
   a committed file. DPAPI-encrypted on Windows.
7. The native command allowlist stays short, and nothing on it runs a program
   or reads a path the page names. An XSS in a native shell reaches everything
   the bridge reaches, so a command has to be safe for a page that has been
   compromised. Adding one means three places: the `#[tauri::command]` in the
   shell, `rahti_native::commands()`, and the generated Tauri capability file.
   A page calls `window.rahtiNative.has("<capability>")` (hyphens) and
   `window.rahtiNative.invoke("<command>")` (underscores). That global is the
   only way in: a reactive block's `pp` is PulsePoint's own scoped object, so
   nothing is attached to `pp`.
   What the user is shown the operating system's way — `alert`, `confirm`,
   `notify`, `notification_permission`, `haptic`, `toast`, `share` — is on the
   list by default and needs no key. Their text is the page's, so it is cut by
   `rahti_native::dialog_text` and its siblings and nothing acts on it; the
   plugins behind them are called from the shell's Rust and granted to no
   page, with one exception that only reads:
   `notification:allow-is-permission-granted`, which the notification
   plugin's own script calls on every page load on Android and which answers
   the boolean `notification_permission` already gives. A command one platform lacks sets `only`, and the bridge does not
   offer it elsewhere. What Tauri has no plugin for on Android (`toast`,
   `share`, `push_token`) goes through `RahtiBridge.kt`, a Tauri Android
   plugin `android_bridge.rs` writes and the shell registers by name; a
   fourth place for those. `push_token` is the one that needs an account, so
   it is on only when `native/google-services.json` exists, a file the user
   places and this tool never writes. What a web page already does in a WebView (clipboard,
   online state, a file input) gets no command.
8. `native/` in a user's project is **theirs**. `init` records a hash per
   generated file, regenerates one whose hash still matches, and leaves an
   edited one alone and reports it. `--force` is the only way to take one back,
   and it never keeps what it replaced.
9. Never write a credential to `rahti.native.json`, to `tauri.conf.json`, or to
   any file this tool generates *inside the project* outside the ignored
   `gen/`. Signing comes from `RAHTI_NATIVE_*` environment variables; without
   the Android ones, a release signs with the machine's own key for the
   identifier, kept outside the project (`release_key.rs`), made once and
   never replaced. A release is never left unsigned, because Android installs
   nothing unsigned. `AUTH_SECRET` is not read at all.
10. The default Content-Security-Policy is `script-src 'self'` with
    `require-trusted-types-for 'script'; trusted-types pulsepoint`, the policy
    a Rahti web deployment sends. PulsePoint runs only the client registry the
    application compiled, so no script needs `'unsafe-eval'` or
    `'unsafe-inline'`, and `NativeConfig::validate` refuses both, with `*`,
    `http:`, `https:` and `data:`, in every directive that governs script
    (`script-src`, `-elem`, `-attr`, and `default-src` when no `script-src`
    is written), read in any case: each lets an XSS run script that reaches
    the command bridge. `form-action 'self'` is in the default because
    `default-src` does not cover a form's target. `style-src 'unsafe-inline'`
    is in the default, because a `style` attribute needs it, and runs nothing.
11. An application's `public/` is compiled into the shell's binary and written
    to internal storage on first launch. Android's package resources are zip
    entries and Tauri reports their directory as the URI `asset://localhost/`,
    which no file server can open — serving them from `resource_dir()` 404s
    every asset on every device.
12. Android needs nine patches applied to the Tauri-generated project on
    **every** build, because `gen/android` is regenerated rather than reviewed:
    the loopback network-security configuration, backup and device transfer
    turned off (`allowBackup="false"` and data extraction rules: the session
    key and the database are otherwise copied off the device), the launcher
    icons from
    `native/icons/android` (the template's own otherwise win), the release
    signing wiring,
    (`keystore.properties` is removed when the build ends),
    the product name in `strings.xml`, the system-bar insets in
    `MainActivity.kt` (edge-to-edge otherwise puts the page under the status
    bar, where it cannot be tapped), the launch screen (`launch_screen.rs`:
    a launch is otherwise a white window, then a blank WebView, then the
    page), downloads (`downloads.rs`: a WebView drops a download it has
    no listener for), cookies (`cookies.rs`: a WebView writes them to disk
    every thirty seconds, so a session set just before the application was
    left was lost), and the bridge (`android_bridge.rs`: `RahtiBridge.kt`,
    the notification's silhouette icon, and the Firebase Gradle wiring when
    `native/google-services.json` is there, removed when it is not). All are
    idempotent and all refuse to guess at a project
    shape they do not recognise. The launch screen is the one with a switch,
    `android.splash.enabled`, and turning it off removes what it installed.
    Kotlin these patches need goes in a file of this tool's own beside
    `MainActivity.kt`, and the activity gains one line that calls it.
13. Agents run this tool as often as people do, and usually keep only the end of
    a build's output. So:
    - Every command ends on its own. Nothing an agent needs may require a
      session that stays running: `dev --target android --detach` puts a
      device on the development server and ends, `dev --target windows
      --detach` does the same with the window, `build --device` installs the
      package, and `dev` without `--detach` is the one that stays.
    - `dev` runs the application under the framework's development server
      and builds only a shell that opens it, on both targets. An edit never
      rebuilds a package, and nothing brings `cargo tauri dev` back.
    - What a command concludes is readable without a terminal: `doctor
      --json`, `devices --json`, `status --json`, `screenshot --json`, and
      `native/.rahti/build.json`, which is written when a build *starts*
      (`state: running`, `pid`, `phase`) and finished with each phase's
      seconds. `status --wait` waits on it. A second build of a project is
      refused while one runs.
    - The full output goes to `native/.rahti/build.log`; a failure prints its
      last lines again, and the last line of every build is its verdict and
      timing.
    - A child's output is piped through `progress::run_logged`, never
      inherited by `build`: on Windows a Gradle daemon started under an
      inherited pipe keeps the caller's pipe open for hours, and the caller
      never sees the build end.
    - Every package is copied to `native/packages/<target>/<profile>/` as
      `<product>-<version>-<variant>[-debug].<ext>`, and that is the only path
      printed, recorded and installed from.
    - Report what this run produced and nothing older, and say what succeeded
      badly: warnings are printed even when nothing blocks the build.
    - A new flag or field is documented in the same change, in `--help`, in
      `docs/native-packaging.md`, and in the generated `native/README.md`
      where a user's agent would look.
14. `cargo-rahti-native` has no image dependency. `icon` writes SVG and lets
    `cargo tauri icon` draw it.
15. A default is what most applications need, on without being asked for.
    New behaviour is designed for shells generated from now on: no
    compatibility path for an older shell, and no switch that exists only for
    one.
16. `android.remote` makes the Android package open a hosted application and
    run no embedded server. That origin is granted no native command and gets
    `hosted_bridge_script`, which offers none. The bundled start page finds
    out whether the address answers with a request of its own, not with a
    command, and tells the launch screen `#offline` when it does not.

17. A package opens on its platform's own route tree: `start.windows`
    (`/_native/desktop`) and `start.android` (`/_native/android`), with `/` left to the
    website. It is a path and never a signal the server reads, because an
    `android.remote` deployment cannot trust one. `init` sets an entry nobody
    set when the tree has a page, `doctor` warns when a `start` has no page,
    and neither writes into the application's `src/`: the pages are the
    application's, and what scaffolds them belongs to the framework.

## What lives in the framework, not here

`initialize_application` and its `StartupError`, `rahti::begin_shutdown`,
`rahti::jobs::finish_shutdown`, the `dev-watch` feature, the `cargo rahti
native` delegation and `cargo rahti generate native-routes` in `cargo-rahti`
are all in the `rahti-dev` workspace. The generated shell calls them through
the application's `pub use rahti` re-export; `rahti-native` must not link its
own production copy, because two framework versions have two shutdown globals.
A change needed here that belongs there is made there and released with the
framework. The same goes for PulsePoint (`pulsepoint-dev`, whose built bundle
the framework copies and this repository never patches) and the Rahti UI
components (`rahti-ui-components`).

Users read `native-packaging.md` through the framework's two hand-kept copies,
`rahti-dev/docs/conventions/` and `rahti-dev/crates/cargo-rahti/assets/docs/`.
A change to it here reaches applications only once those are updated and the
framework is released.

## Commands

```text
cargo fmt --all -- --check
cargo test --workspace
```

The parts that need a platform — the shell compiling, a WebView loading a page,
a bundler producing an installer or an APK — are not reachable from
`cargo test`. Verify those by generating a shell in a real project and building
it, and report an unrun target check as unrun. A generated shell that compiles
is not a package that launches, and a package that launches is not one whose
installer was produced.

## Building against the framework

`[workspace.dependencies] rahti` carries both a `version` and a `path` for the
runtime's integration tests. It is a dev-dependency, not something linked into
a packaged application. The path is what makes those tests build today; the
version is what makes the published dev-dependency resolvable.

It requires `0.5.0`, matching the current publishing checkout. The path names
`../rahti`, not `../rahti-dev` where framework work happens: what these tests
run against should be what actually ships. That release has to land before
this package can. See `PUBLISHING.md`.

## Release Loop

This repository is stage 2 of the Rahti release loop, described in full in
`../rahti-dev/PUBLISHING.md`; `PUBLISHING.md` here covers this package's own
publish. It releases once per framework release, after `rahti` is on
crates.io: bump the version and its pin, move the `rahti` dev-dependency to
the new framework version, update the version strings in this guide and
`PUBLISHING.md`, follow the framework's `rust-version`, run the commands
above, commit `Release native <N> against Rahti <X>`, then publish
`rahti-native` and `cargo-rahti-native`, in that order, with the owner's
go-ahead. Afterwards `cargo install cargo-rahti-native` (stage 3).
