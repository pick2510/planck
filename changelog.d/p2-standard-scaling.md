- Fit to climate (roadmap P2, #67): the colour range can run from the outside air to the inside air, so its colours
  stand for fRsi 0 to 1 and thermograms taken on different days, each with its own climate, compare by colour
  (`range.climate`; Home › Range and the inspector's colour scale, with the inside climate and the outside air). The
  range follows the climate as it changes and as the next file's analysis brings its own; without a climate it stays
  where it was. Fit to image or a range set by hand ends it. Saved with the colour scale as `scale`'s `climate`
  (planck versions from before it refuse such an analysis); `planck-cli render` uses the saved climate's span. The
  default range is unchanged: it follows the image.
