# Changelog entries waiting for a release

Each change adds its entry here as a file of its own, `NAME.md` (named after its branch, `/` written as `-`), instead
of editing `CHANGELOG.md`. Changes made side by side then never edit the same lines, so their pull requests don't
conflict there.

An entry is written as `CHANGELOG.md` holds one: one or more items of a Markdown list, each starting with `- `,
continued lines indented by two spaces, ending with what changes a default where something does. `cargo xtask ci`
checks the form.

When cutting a release, `cargo xtask changelog` moves every entry to the top of `CHANGELOG.md`'s Unreleased section,
newest first (by when git first took each file in), and removes the files; then give the section its version and date.
The next run begins a new Unreleased section above it.
