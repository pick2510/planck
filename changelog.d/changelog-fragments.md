- Changelog entries wait in `changelog.d/`, one file per change, so pull requests open side by side don't conflict
  in `CHANGELOG.md`; `cargo xtask changelog` moves them into it when cutting a release, and `cargo xtask ci` checks
  their form. Changed: a change no longer edits `CHANGELOG.md` directly (`changelog.d/README.md`).
