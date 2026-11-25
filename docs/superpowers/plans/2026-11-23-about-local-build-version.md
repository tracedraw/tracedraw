# About Dialog Local Build Version Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show the upstream TraceDraw version and an optional local package/build version in Help > About TraceDraw.

**Architecture:** `apps/tracedraw/build.rs` will pass an optional `TRACEDRAW_LOCAL_VERSION` build value to Rust compilation. The About banner will keep its upstream version chip and show a localized local-build line only when that value is nonempty. Ordinary upstream builds therefore retain the current banner.

**Tech Stack:** Rust, Cargo build scripts, egui, TOML translations, Cargo unit tests.

**Spec:** `docs/superpowers/specs/2026-11-23-about-local-build-version-design.md`

## Global Constraints

- Keep the upstream Cargo version visible in all builds.
- Show the local build label only when `TRACEDRAW_LOCAL_VERSION` is provided and nonempty.
- Keep the change in the About dialog; do not change the startup splash screen.
- Add the label to all supported language files using the existing translation markers.

## Review Focus

- An unset or empty local version must leave the existing About banner layout and text unchanged; test both values.
- A supplied local version must appear next to the upstream version without replacing it; test exact composed text.
- The local line must be measured into the banner's vertical layout; test the version formatting helper and visually inspect the dialog if a display is available.
- Build-script environment changes must trigger recompilation; verify `cargo:rerun-if-env-changed` and compile once with and once without the variable.
- The new localization key must exist in every supported locale; run the existing localization coverage test.

---

### Task 1: Compile and show the optional local version

**Files:**
- Modify: `apps/tracedraw/build.rs`
- Modify: `apps/tracedraw/src/ui/about.rs`
- Modify: `apps/tracedraw/lang/*.toml` (all supported locales)
- Modify: `docs/behavior/about-and-startup.md`
- Test: `apps/tracedraw/src/ui/about.rs`

**Interfaces:**
- Consumes: Cargo environment variable `TRACEDRAW_LOCAL_VERSION`, optional and supplied at build time.
- Produces: `option_env!("TRACEDRAW_LOCAL_VERSION")` in the application and a localized second version line in the About banner when nonempty.

- [x] **Step 1: Write focused tests first**

Add About-module unit tests that verify the version formatting helper keeps the upstream version and adds the local version when present, while omitting the local line for `None` and an empty string.

- [x] **Step 2: Run the tests to verify the intended failure**

Run: `cargo +1.97.0 test -p tracedraw ui::about::tests --lib`
Expected: the new test fails because local-version formatting is not implemented.

- [x] **Step 3: Implement the build-time value and About line**

Emit `cargo:rerun-if-env-changed=TRACEDRAW_LOCAL_VERSION` from `build.rs`; when the environment value is nonempty, expose it as a Rust compile-time environment value. In `about.rs`, retain the existing upstream chip, place the localized local-build line beneath it, and include its measured height in the banner layout. Add `dialog.local_build` to every locale, marking non-English values with `# mt`. Update `docs/behavior/about-and-startup.md` to describe the optional line.

- [x] **Step 4: Run focused tests and localization coverage**

Run: `cargo +1.97.0 test -p tracedraw ui::about::tests --lib`
Expected: all About tests pass.

Run: `cargo +1.97.0 test -p tracedraw every_language_covers_english_keys --lib`
Expected: localization coverage passes.

- [x] **Step 5: Build and inspect both configurations**

Run a normal build with `TRACEDRAW_LOCAL_VERSION` unset and verify only the upstream version is rendered. Then compile with `TRACEDRAW_LOCAL_VERSION=0.51.0+git.20261123.3.local1` and verify the About dialog displays both `0.51.0` and `Local build: 0.51.0+git.20261123.3.local1`.

- [x] **Step 6: Check formatting and the final diff**

Run `rustfmt +1.97.0 --check apps/tracedraw/build.rs apps/tracedraw/src/ui/about.rs` and `git diff --check`; both must pass.

- [x] **Step 7: Commit the product changes**

Commit the build script, About dialog, translations, and behavior documentation with a sign-off. Keep the planning documents and execution ledger out of the product commit.
