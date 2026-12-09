- A tool pane on the left, as in an image editor. It holds Select (A), Hand (H, or Space held), Zoom (Z), and the
  measurement tools: Spot (S), Box (B), Ellipse (E), Polygon (G), Line (L), Polyline (P) and the magic wand (W).
  Related tools share a slot showing the one last chosen. A right click, a click on its corner mark, or holding it opens the others.
  - `ui.tool {tool}` chooses a tool; `ui.tools {on}` shows or hides the pane, as View › Window › **Tools** does.
  - The Box and Ellipse tools draw by dragging. The Zoom tool zooms in on a click, out on Alt+click, and to a dragged
    rectangle.
  - Over the picture a measurement tool's cursor is drawn by planck: a crosshair open at its point with the tool's
    sign. It is dark over light colours and light over dark ones. The Polygon cursor fills when a click would close
    the polygon. A box or ellipse being drawn, or resized by a corner, shows its size in pixels beside the pointer.

  Changed defaults:
  - The pane is shown, and its choice is kept.
  - A tool stays chosen after each shape until another is chosen or Esc goes back to Select. Line, Polyline, Polygon
    and the magic wand used to draw one shape, or stay until stopped.
  - A tool stays across files and while the report shows; it goes back to Select where it can't be used (the visible
    photo shown, say).
  - The measurement tools and the magic wand wait while a folder search looks (a click would add to the file being
    left). The wand is no longer stopped by stopping the search, by another file or by showing the report.
  - The ribbon no longer has Spot, Box, Ellipse, Polygon, Line, Polyline or Magic wand. They are in the pane;
    `ui.drawLine`, `ui.drawPolyline` and `ui.drawPolygon` choose those tools (choosing one again no longer stops it;
    a shape begun stays); `ui.wand` turns the Magic wand tool on, or off to Select, as before.
  - Under the Box or Ellipse tool, a drag that starts on a measurement draws instead of moving it. Under Select
    nothing changed.
  - The image's own gestures are the Select tool's: a double-click adds a spot, Shift+drag draws a box,
    Ctrl+Shift+drag (Cmd+Shift+drag on a Mac) an ellipse, and a drag moves a measurement only under Select. Under Hand a drag pans, under Zoom
    it zooms, under Spot a click places one.
  - `ui.wand {"tolerance": …}` without `on` only sets the tolerance. Before, it also turned the wand on (showing
    the thermal image) or off.
  - Esc, when nothing else is to close, goes back to the Select tool.
  - Over the picture, a measurement tool's or Zoom's cursor replaces the system crosshair.
