# About dialog local build version

## Intent

Show the upstream TraceDraw version and, for locally packaged builds, the
separate local package/build version in Help > About TraceDraw. This makes the
fork build identifiable while leaving upstream builds unchanged.

## Goals and constraints

- Always keep the Cargo/upstream version visible.
- Show a localized “Local build” label and the supplied local version only when
  a local build explicitly provides one.
- Supply the local package version to the compiler through
  `TRACEDRAW_LOCAL_VERSION`; normal upstream builds leave it unset.
- Keep the version information in the About dialog banner. The splash screen is
  outside this change.
- Preserve the existing About layout when no local version is supplied.

## Approaches

- **Build-time local version (chosen):** pass the local package/build version
  in `TRACEDRAW_LOCAL_VERSION` and compile it into the About dialog. Upstream
  builds keep the current display. Local package builds must pass the value
  when compiling.
- **Git commit ID:** derive and display the checkout's commit automatically.
  This is convenient but would also add commit IDs to ordinary upstream builds
  and would not match the package's local version string.
- **Hard-coded local label:** add fixed text to the dialog. This would become
  stale as the fork's package version changes.

## Implementation calls

- Add build-script support for the optional environment variable and have the
  About banner render the upstream version plus a second local line when set.
- Add the translated label to all supported language files, following the
  repository's existing translation markers.
- Add tests for both an unset local version and a supplied local version.
- For the current local package, compile with the same version used for the
  Debian package (`0.51.0+git.20261123.3.local1`), then rebuild the package.
  The local value is opt-in at build
  time so an ordinary upstream build remains unchanged.

## Non-goals

- Changing Cargo's upstream version or Debian package versioning policy.
- Adding a commit hash, runtime update check, or local version preference.
- Changing the startup splash screen.
