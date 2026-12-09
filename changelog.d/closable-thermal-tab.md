- Close the file: the **Thermal image** tab over the picture is shown whenever a file is open, with a × that closes
  the file (also File › *Close*, Ctrl+W, or a middle click on the tab). Its report closes with it. With changes to
  the analysis not saved, planck first asks whether to save them, as before opening another file. Nothing is shown
  then, and no folder is browsed; an open project stays open. The new engine command `file.close` does the same in
  `planck-cli run` and MCP. Changes a default: the tab bar over the picture is always there while a file is open
  (before, only while the report was open), so the picture has about 30 points less height; a file opened after
  closing one shows its thermal image, not the report; Ctrl+W (Cmd+W) and a middle click on the Thermal image tab
  close the file (in a text field Ctrl+W stays the field's; in a browser the browser's tab closes, as before).
