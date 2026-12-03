---
name: jxc-frontend-deploy
description: Rebuild and redeploy the Dioxus wasm frontend for the JXC ERP after any change under crates/web. Use when the user edits web UI components, CSS, api.rs, or layout and wants to see the change in the running app, or when a fresh build is requested. Do not use for backend-only changes under crates/server, crates/application, or migrations.
---

# JXC Frontend Deploy

JXC embeds the Dioxus wasm bundle inside the `jxc-server` binary at compile time. A plain `cargo build` does NOT refresh the wasm, and a debug `dx build` writes to the wrong output directory. Running the wrong combination is the #1 cause of "the change doesn't show up" or "response format error" bugs.

## The only correct sequence

Always use the project scripts in order. Do NOT hand-roll `cargo build` or `dx build` unless a script step fails and you are debugging it.

1. Stop any running dev server: `.\scripts\dev-stop.cmd`
2. Build frontend + embed into server: `.\scripts\dev-build.cmd`
   - This runs `dx build --platform web --release --package jxc-web`
   - Then `cargo build -p jxc-server --no-default-features --features sqlite,embedded-web`
3. Start dev server: `.\scripts\dev-start.cmd` (listens on http://127.0.0.1:3100, `WEB_MODE=embedded`)
4. Tell the user to hard-refresh the browser with `Ctrl+F5` — the wasm asset is aggressively cached (`public, max-age=31536000, immutable`).

## Why this exact sequence

- `crates/server/build.rs` reads wasm from `target/dx/jxc-web/release/web/public` by default. A debug `dx build` writes to `target/dx/jxc-web/debug/...` and is silently ignored. Always pass `--release` to `dx build`.
- `crates/server/build.rs` only runs when the `embedded-web` cargo feature is enabled. Building with just `--features sqlite` produces a server with NO embedded wasm (or a stale one from a previous release build). Always use `--features sqlite,embedded-web`.
- **`dx build` never cleans old assets.** Each run adds a new-hash wasm + JS pair into `target/dx/jxc-web/release/web/public/assets/` without deleting the previous ones. `build.rs` then embeds *every* file in that directory. After several iterations this accumulates dozens of stale wasm builds, and the browser / server may serve a cached one from an old code version. Before a production deploy, always `Remove-Item -Recurse -Force target/dx/jxc-web/release/web/public` first, then `dx build --release`.
- The frontend talks to the same origin the server serves from (`API_BASE=""` in wasm mode). There is no separate API dev server — do NOT run `dx serve` on 8080 expecting it to proxy to 3100 unless `JXC_API_BASE_URL` is explicitly configured.
- If multiple `jxc-server.exe` processes are running (`Get-Process jxc-server`), kill the stale ones before starting a new one; port 3100 may be held by an old binary.

## Verification after deploy

After step 3, sanity-check that the new binary is actually serving new code:

```powershell
# Confirm 3100 is held by the binary you just built
netstat -ano | findstr ":3100"
# Confirm the API still returns the expected shape (login first, then)
(Invoke-WebRequest -Uri "http://127.0.0.1:3100/api/<some-endpoint>" -WebSession $s -UseBasicParsing).Content
```

Default dev credentials: username `admin`, password `admin12345` (only used for fresh DB bootstrap).

## Anti-patterns that waste cycles

- Running only `cargo build --bin jxc-server --features sqlite` after a frontend edit — wasm stays stale.
- Running only `dx build` without `--release` — output goes to debug dir, ignored by build.rs.
- Editing `crates/web/src/*.rs` and then telling the user "compiles fine, reload" without rebuilding the server binary.
- Believing a 500 / serialization error on the new page is a backend bug before confirming the embedded wasm is the fresh build. The fastest check: `curl` the API directly with cookies; if the API returns correct JSON, the frontend wasm is almost certainly stale.
