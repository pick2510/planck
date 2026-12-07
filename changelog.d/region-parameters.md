- A measurement can be read with its own emissivity, reflected temperature and distance instead of the image's, for
  an object unlike the rest of the scene (`measure.setParameters`, `measure.clearParameters`, Own parameters in the
  Parameters card). Its reading, histogram, profile, uncertainties, differences and copied readings use them; the
  saved analysis keeps them (`parameters` on the measurement), copied measurements carry them (`measure.add` takes
  `parameters` per item), the statistics saved tell them (`own_…` columns in CSV, `parameters` in JSON), and MCP's
  `inspect` shows them. Changed: nothing by default; an analysis with them is refused by an older planck.
