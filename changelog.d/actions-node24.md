- The build workflow uses the current releases of its GitHub actions, which run on Node.js 24. Changes a default: a
  release job run again for the same tag replaces the release's notes, edits by hand included, with newly generated
  ones; before, it kept them and added the generated ones again.
