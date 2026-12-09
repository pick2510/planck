- Close the file: the **Thermal image** tab over the picture is shown whenever a file is open, with a × that closes
  the file (also File › *Close*, Ctrl+W, or a middle click on the tab). Its report closes with it. With changes to
  the analysis not saved, planck first asks whether to save them, as before opening another file. Nothing is shown
  then, and no folder is browsed; an open project stays open. The new engine command `file.close` does the same in
  `planck-cli run` and MCP, without asking: changes not saved are let go of, so save them first (`analysis.save`)
  to keep them. Changes a default: the tab bar over the picture is always there while a file is open
  (before, only while the report was open), so the picture has about 30 points less height; a file opened after
  closing one shows its thermal image, not the report; Ctrl+W (Cmd+W) and a middle click on the Thermal image tab
  close the file (in a text field Ctrl+W stays the field's; in a browser the browser's tab closes, as before).
- A save question about leaving a file is no longer left to act on the next one when a browse begun earlier shows
  that file under it. What was asked about the file before (browsing on from it, closing it, applying an analysis to
  it) is dropped; quitting, or a file chosen or dropped to open, goes ahead at once. While the question is up,
  what would leave the file, save its analysis or paste into it waits for its answer (← / →, Ctrl+O, Ctrl+S,
  Ctrl+V, a dropped file, the macOS menu's items); quitting still goes ahead.
- On macOS, File › *Close* (Cmd+W) in the menu bar closes the file, as in the window, and is greyed out with no file
  open or while planck asks whether to save. Changes a default: Cmd+W closed the window, which quit planck; the
  window still closes by its button or Cmd+Q. The menu's Close Window item is gone.
