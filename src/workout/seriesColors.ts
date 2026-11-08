/**
 * The recordings' series colors, light and dark, from the theme's picked hues (`theme.ts`):
 * blue as picked, orange darker so its line reads on a white surface, green darker in light
 * mode and turned toward emerald in dark mode, so it reads on the near-black chart and stays
 * apart from the orange for color-blind riders (checked with the dataviz palette validator).
 * The recording chart and the ride screen's chart share them.
 */
export const SERIES_COLORS = {
  power: { light: '#1679e4', dark: '#1679e4' },
  targetPower: { light: '#ce9200', dark: '#c28900' },
  heartRate: { light: '#007f2c', dark: '#00ad72' },
};
