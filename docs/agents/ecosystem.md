# The Rahti Ecosystem, for Agents Working Here

> **DEVELOPMENT ONLY. NOT PRODUCTION DOCUMENTATION.**
>
> This file is a map for AI agents and maintainers working *in this
> repository*. It describes the sibling checkouts on the maintainer's machine
> so a bug can be traced across the boundary between rahti-native, the
> framework, PulsePoint and Rahti UI.
>
> - It is **not** user documentation. The user-facing account is
>   `docs/native-packaging.md`, which ships into every scaffolded application.
>   Where the two disagree about behaviour, `native-packaging.md` and the code
>   win, and this file is what gets corrected.
> - It is **never** shipped: it is outside both crates, so `cargo publish`
>   does not package it, and it must not be copied into
>   `rahti-dev/crates/cargo-rahti/assets/docs/`, into `docs/conventions/` of
>   any application, or into a generated `native/README.md`.
> - Paths in it are this machine's development layout. Nothing a packaged
>   application does at runtime may depend on any of them.
> - It is a snapshot (surveyed 2026-12-03). Verify a path, a name or a line
>   before acting on it; a sibling repository moves on its own schedule.

## The checkouts

Everything Rahti sits side by side under
`C:\xampp\htdocs\projects\Rust\rahti-framework\`; PulsePoint lives apart.

| Checkout | What it is | Role for this repo |
| --- | --- | --- |
| `rahti-dev/` | Framework development workspace and its demo application | Where `initialize_application`, `begin_shutdown`, the CSP, auth, the router and `cargo rahti native` live. Framework fixes are made **here**. |
| `rahti/` | The framework's publishing checkout | What this repo's `rahti` dev-dependency points at (`../rahti/crates/rahti`). Never edited directly for a feature; it receives stage-1 patches. |
| `rahti-ui/` | `cargo-rahti-ui`, a CLI that copies component source into an application | No runtime code. Only matters when a UI bug traces back to what it installed. |
| `rahti-ui-components/` | A Rahti *application*: the component corpus, its docs site, and the catalog `rahti-ui` downloads from | The upstream for every `src/components/rahti_ui/*.rs` an application has. It is itself natively packaged (an older shell; see below). |
| `rahti-icons/`, `rahti-web/`, `rahti-vscode/` | Icons, the documentation site, the editor extension | Rarely relevant here. |
| `C:\xampp\htdocs\projects\pulse-point\pulsepoint-dev\` | PulsePoint, the client-side reactive runtime (TypeScript) | Built to `dist/pp-reactive-v2.min.js`, which Rahti copies into every application. Runtime fixes are made **here**. |

The release loop that ties them together is `rahti-dev/PUBLISHING.md`. This
repository is stage 2 (after `rahti` is on crates.io); `rahti-ui-components`
and `rahti-web` are stage 4. Its rules apply here too: no legacy paths, the
owner starts every release, `cargo publish` and `git push` need the owner's
go-ahead.

## Who owns what

A bug is fixed in the repository that owns the behaviour, then released
through the loop. A workaround in the shell for a framework or runtime bug is
the wrong fix.

| Behaviour | Owner | Where |
| --- | --- | --- |
| Packaged paths, loopback server, launch gate, session key, `rahti.native.json`, command allowlist, `window.rahtiNative` bridge script | rahti-native | `crates/rahti-native/src/` |
| `init`, `doctor`, `build`, the generated Tauri shell, the Android patches | rahti-native | `crates/cargo-rahti-native/src/` (table in `AGENTS.md`) |
| `initialize_application`, `ApplicationRuntime`, `StartupError` | framework scaffold | `rahti-dev/crates/cargo-rahti/src/templates.rs` (`lib_rs`); demo copy in `rahti-dev/src/lib.rs` |
| `begin_shutdown`, `shutdown_signal`, `watch_shutdown` | framework | `rahti-dev/crates/rahti/src/shutdown.rs` |
| `jobs::finish_shutdown` | framework | `rahti-dev/crates/rahti/src/jobs.rs` |
| `dev-watch` feature (the `public/` watcher) | framework | `rahti-dev/crates/rahti/Cargo.toml`, `src/dev.rs` |
| Default CSP and security headers on the web | framework | `rahti-dev/crates/rahti/src/security.rs` (`baseline`) |
| Auth settings, `AUTH_SECRET`, cookie name | framework | `rahti-dev/crates/rahti/src/auth.rs` |
| Upload limits and spill directory | framework | `rahti-dev/crates/rahti/src/upload.rs` |
| CSRF cookie and RPC wire | framework + PulsePoint | `rahti-dev/crates/rahti/src/rpc.rs`; `pulsepoint-dev/ts/RpcClient.ts` |
| `cargo rahti native …` delegation | framework | `rahti-dev/crates/cargo-rahti/src/native.rs` |
| `cargo rahti generate native-routes` (the `/desktop` and `/android` trees) | framework | `rahti-dev/crates/cargo-rahti/src/generate.rs` (`native_routes`) |
| The client registry `/_rahti/client.js` | framework | `rahti-dev/crates/rahti/src/client.rs` |
| Mount, hydration, SPA navigation, hooks, Trusted Types policy | PulsePoint | `pulsepoint-dev/ts/` |
| Component markup and scripts | rahti-ui-components (upstream), then the application (its copy) | `rahti-ui-components/src/components/rahti_ui/` |

## The contract between the shell and the framework

The generated shell (`crates/cargo-rahti-native/src/shell.rs`) reaches the
framework only through the application crate, never through a `rahti` of its
own: a second framework version would have a second shutdown global.

```rust
// In the application's src/lib.rs, written by `cargo rahti new`:
pub use rahti;
pub struct ApplicationRuntime { pub router: axum::Router, pub host: &'static str, pub port: u16 }
pub struct StartupError { pub step: &'static str, pub message: String }
pub async fn initialize_application() -> Result<ApplicationRuntime, StartupError>;
```

`initialize_application` takes no arguments; it reads the process
environment, so the shell sets everything first. In order:

1. `AppPaths` resolves data, config, cache and the database outside the
   installation directory.
2. `public/` is staged from the binary to internal storage (release), or read
   from the project (debug).
3. `paths.apply_environment` sets `RAHTI_PUBLIC_DIR` and `RAHTI_SPILL_DIR`.
   The framework reads `RAHTI_PUBLIC_DIR` when `router()` is built, and
   `RAHTI_SPILL_DIR` on the first upload that spills, both cached in a
   `OnceLock` — setting them later does nothing.
4. `DATABASE_URL` is rewritten only for `database.mode: sqlite-local`.
5. Debug builds only: `apply_development_env` applies `development.env` from
   the project's `.env`. It may not name `AUTH_SECRET`, `AUTH_COOKIE_NAME`,
   `RAHTI_DEV`, `RAHTI_PUBLIC_DIR` or `RAHTI_SPILL_DIR` (`RESERVED_ENV` in
   `crates/rahti-native/src/config.rs`).
6. `install_session_secret` sets `AUTH_SECRET` (and `AUTH_COOKIE_NAME` from
   `auth.cookieName`). Outside dev mode `rahti::auth` **exits the process** on
   a missing or placeholder secret, so a packaged app that closes at once
   usually failed here or in step 7.
7. `initialize_application()`: timezone (`APP_TIMEZONE`), database,
   migrations, auth/authorization configuration, jobs (`"jobs"` is a step too,
   though its doc comment omits it), `routes::router()`. The shell reports
   `StartupError.step`.
8. `rahti_native::secure(router, token)` adds the launch gate, then the
   native security headers. The native CSP comes from `rahti.native.json`,
   not from `rahti::security`.
9. On exit: `{app_lib}::rahti::begin_shutdown()`, the server's graceful
   shutdown (5 s), then `{app_lib}::rahti::jobs::finish_shutdown()`.

`doctor` checks only that `src/lib.rs` contains
`pub async fn initialize_application` (`project.rs`). A scaffold change to its
signature is a breaking change for every generated shell, and has to be made
in `templates.rs` and `shell.rs` together.

`RAHTI_DEV` (`1|true|on|yes`, else `cfg!(debug_assertions)`) is the
framework's dev switch: it relaxes the auth secret, the CSP's
`connect-src`, HSTS and the dev routes. The shell states it; nothing else may.

## PulsePoint inside a packaged WebView

Source: `pulsepoint-dev/ts/`. Guidance: `pulsepoint-dev/CLAUDE.md`. Checks:
`npm run check`; build: `npm run build`. The shipped file is
`dist/pp-reactive-v2.min.js`, copied byte-for-byte over
`rahti-dev/public/js/pp-reactive-v2.min.js` and
`rahti-dev/crates/cargo-rahti/assets/js/pp-reactive-v2.min.js`. It is never
edited in place, and the native bridge never patches it.

How a page boots: `public/js/main.js` imports the runtime, then
`/_rahti/client.js` (the registry compiled from every `html!` binding,
handler and script), then calls `pp.mount()`. The browser compiles nothing,
which is why `script-src 'self'` is enough and `NativeConfig::validate` can
refuse `'unsafe-eval'`, `'unsafe-inline'` and every source wider than a named
host.

What matters to this repository:

- **Trusted Types.** `ts/TrustedTypes.ts` creates the one policy,
  `pulsepoint`. Every `innerHTML`/`DOMParser` write in the runtime goes
  through it. Under `trusted-types pulsepoint`, any other script — including
  the injected bridge — that assigns an HTML string to a sink, or creates a
  policy of its own, throws. The bridge script must stay DOM-API only.
- **Why not `pp.native`.** A component's `pp` is a fresh object from
  `createComponentRuntime` (`ts/pp-utilities.ts`), holding only
  `PUBLIC_METHODS` and hooks, and scope lookup finds it before `window.pp`.
  So a property added to the global `pp` is invisible to a reactive block,
  and the bridge attaches nothing to it. Pages use `window.rahtiNative`;
  Rahti's `html!` refuses a bare lower-case global, so the `window.` prefix
  is required.
- **Mount cloak.** `pp.mount()` hides the body (`opacity:0`, `inert`,
  `aria-busy`) until a `requestAnimationFrame`. A WebView that is hidden at
  launch runs no rAF, so the page stays blank and untappable until shown. A
  blank packaged window with `<style id="pp-disable-transitions">` still in
  the head is this, not a server failure.
- **Navigation.** Same-origin links are fetched with `X-PP-Navigation` and
  swapped in with `pushState`; `target="_blank"` and `download` links are left
  to the WebView (and to this repo's navigation handler and `downloads.rs`).
  A navigation error, a 15 s timeout or a root-layout change falls back to
  `window.location.href`, a full load from the loopback server. Android Back
  reaches the history stack only through the shell.
- **CSRF on loopback.** `__Host-pp_csrf` needs HTTPS, so on
  `http://127.0.0.1:<port>` the runtime looks for `pp_csrf_<port>`, then
  `pp_csrf` (`ts/RpcClient.ts`; server side `rahti/src/rpc.rs`). An RPC that
  fails with a CSRF error in a package and not on the web starts here.
- **Per-launch port.** The embedded server binds an OS-assigned port, so the
  origin changes every launch and `localStorage` starts empty each time.
  `rahti_ui::resizable` already stores its layout in a cookie when
  `window.rahtiNative.available` is true for exactly this reason. Any other
  `localStorage` use in an application (a theme toggle, for one) loses state
  between launches.
- **Console strings worth grepping:** `[PP-ERROR] Unregistered client
  handler`, `Component script unavailable`, `Template Expression Failed`,
  `The "pulsepoint" Trusted Types policy could not be created`,
  `Refusing cross-origin script URL`, `Navigation error:`, `RPC error:`.

## Rahti UI inside a packaged WebView

`cargo rahti-ui add <name>` copies `rahti-ui-components/src/components/rahti_ui/<name>.rs`
into the application's `src/components/rahti_ui/`, records a SHA-256 in
`rahti-ui.json`, and writes the theme (`src/app/globals.css`,
`src/app/_vendor/tw-animate-css.css`) on first install. The installed files
are the application's and may have been edited: compare them with upstream,
or with the hashes, before blaming the corpus.

What touches this repository:

- **`native_navigation.rs`** is the one component built for packages. It
  stays `hidden` until `window.rahtiNative.platform` is there, then sets
  `data-native-platform` and `data-native-mode`. It calls no command, so a
  navigation that never appears means the bridge script was not injected.
- **`resizable.rs`** reads `window.rahtiNative.available` (see the port note
  above).
- **`toast.rs`** publishes its own `window.toast` (an HTML toast). It does
  not delegate to `rahtiNative.invoke("toast")`; the two are independent and
  can both show.
- **Dialogs** (`dialog`, `alert_dialog`, `sheet`, `drawer`) use `<dialog>` and
  `showModal()`; nothing in the corpus calls `window.alert`/`confirm`, so
  native dialog commands are never reached from it.
- **Popovers** (`popover`, `tooltip`, `hover_card`, `dropdown_menu`,
  `context_menu`, `menubar`) need the Popover API. The bridge script warns on
  a WebView without it (`docs/native-packaging.md`).
- **Inline styles.** `chart.rs` and `scroll_area.rs` emit `<style>`; several
  components use `style=`. Removing `'unsafe-inline'` from `style-src` breaks
  charts, toasts and scroll areas — which is why the native default keeps it.
- **`drawer.rs`, `dialog.rs`, `alert_dialog.rs`, `sheet.rs`** push a history
  entry while open so Android Back closes them.
- **Fonts.** The corpus site self-hosts Inter for the self-only CSP; an
  application installed from `rahti-ui` gets the system font stack.

### Where the corpus is behind this repository

Surveyed 2026-12-03. Each is fixed in `rahti-ui-components`, not worked
around here.

| Gap | Effect | Fix upstream |
| --- | --- | --- |
| No `src/native/android/` or `src/native/desktop/`, no `start` | The package opens the documentation website | `cargo rahti generate native-routes`, then `init` |
| `native/` generated by 0.0.59 | Allowlist of five commands, a README that says `pp.native.invoke` | `cargo rahti native init --force` at stage 4 |
| `docs/conventions/native-packaging.md` is an older copy | Its agents read outdated native rules | `cargo rahti upgrade` at stage 4 |

Fixed in its working tree on 2026-12-03 and not yet released:
`NativeNavigationShell` reads `window.rahtiNative.platform` (no command, so it
works on an `android.remote` page); `dialog.rs`, `alert_dialog.rs` and
`sheet.rs` own a history entry while open, as `drawer.rs` does; the docs
site's theme is a cookie, not `localStorage`.

`rahti-ui-components` is itself packaged (`rahti.native.json`, `native/`), but
with an older shell (`rahti-native = "0.0.59"` at the time of the survey): its
allowlist has only `platform`, `app_version`, `app_data_dir`, `open_external`
and `choose_file`, and its `native/README.md` still speaks of
`pp.native.invoke`. Treat it as a stale sample, not as what this repository
generates today. It is refreshed in stage 4.

## Where the user-facing native documentation lives

`docs/native-packaging.md` here is the canonical text. Copies exist in:

| Copy | How it gets there |
| --- | --- |
| `rahti-dev/docs/conventions/native-packaging.md` | by hand; must equal the next one (a framework test checks) |
| `rahti-dev/crates/cargo-rahti/assets/docs/native-packaging.md` | by hand; `include_str!`'d into `templates.rs` `CORE_DOCS`, so every `cargo rahti new` and `upgrade` writes it to the application's `docs/conventions/` |
| `rahti-ui-components/docs/conventions/`, `rahti-web/docs/conventions/` | `cargo rahti upgrade` in stage 4 (`rahti-web`'s copy is a local edit: never `--force`) |

So a change to `native-packaging.md` reaches users only when the framework
copies are updated and the framework is released. When they differ from this
repository's file, the framework copies are behind. The scaffolded
application's `AGENTS.md` also carries a short "Native packaging for agents"
section (`rahti-dev/crates/cargo-rahti/src/templates.rs`); keep it consistent
with `native/README.md` and `--help`.

## Symptom → where to look

| Symptom in a package | Look first at |
| --- | --- |
| Window closes immediately, release only | `AUTH_SECRET` handling (`secret.rs`) and `rahti::auth` strictness; `StartupError.step` in the shell's output |
| Every asset 404s on Android | `stage_embedded_assets` and `RAHTI_PUBLIC_DIR` ordering (convention 11 in `AGENTS.md`) |
| Blank page that becomes visible later | PulsePoint mount cloak waiting on rAF |
| Blank page with a console CSP/Trusted Types error | `security.csp` in `rahti.native.json` vs `NativeConfig::validate`; any script writing HTML outside the `pulsepoint` policy |
| `window.rahtiNative` present but a command missing | the three (four on Android) allowlist places in convention 7; `only` for platform-limited commands |
| `pp.native` undefined | expected: it does not exist. Use `window.rahtiNative`. |
| RPC fails with CSRF in a package only | `pp_csrf_<port>` naming in `RpcClient.ts` and `rahti/src/rpc.rs` |
| Settings forgotten between launches | `localStorage` on a per-launch origin |
| Menus or tooltips do nothing | Popover API missing in the device's WebView |
| Native navigation never appears | bridge injection (`window.rahtiNative.platform`) |
| Shutdown hangs or jobs lost | `begin_shutdown` then `jobs::finish_shutdown` in the shell's `stop` |
| A user reads outdated native docs | framework copies of `native-packaging.md` behind this repository's |

## Running the siblings

| Checkout | Checks |
| --- | --- |
| `rahti-native` | `cargo fmt --all -- --check`, `cargo test --workspace` |
| `rahti-dev` | `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`; demo app `cargo run`, then `cargo run -p cargo-rahti -- status` |
| `pulsepoint-dev` | `npm run check`, `npm run build`; live page `npm run live` (port 4180) |
| `rahti-ui` | `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` |
| `rahti-ui-components` | `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo rahti fmt --check` |

A packaged behaviour is verified only by generating a shell in a real
application and building it (`AGENTS.md`, Commands). `rahti-dev` excludes
`native/` from its workspace, so it can host one.
