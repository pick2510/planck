- A panorama shows its seams: its TIFF keeps which frame measured each pixel (a second page), the Image card's Seams
  (`ui.seams`) draws where the frames meet, and the reading under the pointer names the pixel's frame; over MCP,
  `inspect` lists the frames (`panorama_frames`) and `temperature_at` names a pixel's (`panorama_frame`).
- Changes a default: a panorama's TIFF has a second page (one byte a pixel; programs reading one page still get the
  temperatures alone); panoramas saved before have none, and open without seams.
