- Alarm limits keep their place exactly: changing what an alarm checks without a new limit (say from the temperature
  to fRsi) no longer rounds the limit to a billionth when that would move it past a reading at the old limit (an
  alarm above 0 °C, with 20 °C inside and -10 °C outside, became fRsi 0.333333333, just below 0 °C, so a reading of
  0 °C crossed it). A limit on the difference to the inside air typed in °F is converted to kelvin in double
  precision (-18 °F is now -10 K, not -10.000000265 K). No default changes.
