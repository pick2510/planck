- Fit to climate (roadmap P2, #67): once the inside climate and the outside air are given, the colour range can run
  from the outside air to the inside air, so smooth colours or even bands stand for fRsi 0 to 1 and thermograms taken
  on different days, each with its own climate, compare by colour (`range.climate`; Home › Range and the inspector's
  colour scale). The range follows the climate as it changes and as the next file brings its own; without a climate
  it stays where it was. Fit to image or a range set by hand ends it. Saved with the colour scale as `scale`'s
  `climate` (planck versions from before it refuse such an analysis); `planck-cli render` uses the saved climate's
  span. The default range is unchanged: it follows the image.
- Choosing Fit to image or Fit to climate by hand on a file whose analysis set that same mode now counts as a
  choice: it goes on to the next file as last shown (with a climate changed since). Before, the next file went back
  to the mode from before the analysis.
