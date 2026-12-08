- Alarm thresholds (roadmap P1, configurable temperature thresholds): a named limit above or below which a
  measurement's maximum, minimum, mean or median raises the alarm, for every measurement or the ones chosen. Each
  measurement it checks is crossed, clear, or undecided where the limit lies within twice the reading's standard
  uncertainty (k = 2; the median is checked as it is); a measurement with local parameters is checked as it is read.
  **+ Alarm** in the inspector's Measurements card (or Measure › Alarm) adds one; its statistic, side, limit, the
  measurements it checks and its name are set in the card, and its ✕ removes it. A measurement's row and its label
  on the image show ▲, ▼ or ? for the alarms it raises; the colour bar marks each limit. Removing a measurement
  removes the alarms that checked only it. Commands `measure.addThreshold`, `measure.setThreshold`,
  `measure.removeThreshold`; `planck-cli inspect --alarm "[NAME=]above|below:TEMP[:STAT][@A,B,…]"` (`thresholds` in
  `--json`). The saved analysis keeps them (`thresholds`, written only when there are any; still version 1), the
  measurements export's JSON holds them with each measurement's verdict and its CSV an `alarms` column, and the MCP
  server's `inspect` gives them. New icon Alarm. Changed defaults: the Measure tab's Add group has one more button,
  so the groups after it move right; the Measurements card has one more add button.
