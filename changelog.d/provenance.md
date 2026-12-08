- Each measurement tells where the parameters of its reading come from (roadmap P1, parameter provenance): for each
  one its value and whether it is the file's, changed (with the file's value) or local, and for a measurement
  without local parameters the measurements whose local parameters part of it is read with. The viewer shows what
  isn't the file's on hover over a reading in the Measurements card ("Read with the file's parameters, except …";
  nothing added to the card itself), and with the pointer on the image the status bar names the measurement whose
  local parameters the pixel under it is read with, as MCP `temperature_at` and `planck-cli at` do
  (`local_parameters_of`); the measurements export's JSON has `readWith`, MCP `inspect` and `planck-cli inspect
  --json` have `read_with`, and `planck-cli inspect` prints a line under a measurement where any parameter isn't the
  file's or part of it is read with another's local parameters (it replaces the "read with local …" line). Changed
  defaults: the measurements export's JSON has one more key per measurement of a radiometric file; the CSV is
  unchanged.
