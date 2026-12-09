- `planck-cli mcp` without `--read-root` or `--write-root` reads and writes in the folder it is started in. Claude
  Code starts it in the project's folder, so `claude mcp add --scope user planck -- planck-cli mcp` serves every
  project. Started without the flags in the home folder, a folder holding it or the file system's root, it refuses to start.
  Changed defaults: both flags are optional, defaulting to the current folder (they were required).
