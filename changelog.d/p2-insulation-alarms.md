- Insulation alarms (roadmap P2, #67): with the inside climate, an alarm can check a measurement's statistic as its
  temperature factor fRsi (with the outside air) or as its difference to the inside air in kelvin, instead of its
  temperature (`measure.addThreshold`'s `on`: `frsi` or `insideDifference`; in the viewer a menu in the alarm's row,
  once a climate is given). The verdict allows for the reading's uncertainty, scaled the same way; without the climate
  it needs an alarm says "no climate". Changing what an alarm checks keeps its limit where it lies on the temperature
  scale, and the colour bar marks it there. Saved in the analysis (`thresholds`' `on`, left out for the temperature);
  `planck-cli inspect --alarm` takes it as `below:0.7:min:frsi`. Changes a default: an alarm row has the new menu
  when a climate is given; a limit typed in an alarm's row (on the temperature too) is given at Enter or when the
  field is left, not at each key; `planck-cli inspect`'s text writes an alarm's rule with its unit (`max above 60 °C`, as
  before) and a limit message says "a number (°C, fRsi or K)" where it said "a temperature (°C)".
