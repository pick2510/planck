- The panorama window shows a small picture of each file, and This burst ticks the open file and the files beside it
  each shot within 90 s of the one before: by the capture times the files record, else (on the desktop) by when the
  files were written, never one kind of time against the other; at most 64 frames. The engine's thumbnails
  (`Thumb::Ready`) tell when their file was shot (`shot`).
- Changes a default: `App::strip_loading` is also true while the panorama window waits for thumbnails, so what waits
  for it (`ui_shot`'s settle) waits for the window's pictures too.
