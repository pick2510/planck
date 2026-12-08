- The picture uses local parameters: each pixel inside a measurement with local parameters is read with those, and
  where several cover a pixel the one listed last is taken (roadmap P1, overlapping regions). What is shown, the colour
  scale's range while it follows the image, the temperature under the pointer and its uncertainty (also a copied
  temperature, MCP `temperature_at` and `planck-cli at`), the Image card's statistics, the hottest and coldest pixel,
  the whole image's histogram, hot and cold spots, the magic wand, the temperatures saved, a comparison and the
  uncertainty map read them, and so does every measurement without local parameters. A measurement with local
  parameters still reads with its own throughout its shape. Changed defaults: none while no measurement has local
  parameters; with them, the picture, the range, the pointer's temperature, the saved temperatures and the readings of
  measurements around them change as described.
