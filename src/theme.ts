import { createSystem, defaultConfig, defineConfig } from '@chakra-ui/react';

/**
 * The app's Chakra system: the default one with our own hues. Each picked scale is built
 * around one main color, the step the `solid` token uses: red #b32b1e (600), orange #f3ac03
 * (600), yellow #e8c842 (300), green #238f3b (600), teal #23bcad (600), blue #1679e4 (600).
 * The other steps keep Chakra's lightness (re-spaced on the side the pick moved into), so
 * `subtle`, `fg` and the rest keep their contrast, and take the pick's hue and chroma
 * (never more chroma than the pick; hue drifting at most 10° per scale, yellow's turning amber
 * in its dark steps as Chakra's does). Cyan, purple and pink, unused so far, are Chakra's with
 * 60 % of their chroma. Gray is Chakra's own. The chart series are in
 * `workout/seriesColors.ts`.
 *
 * The font is Plus Jakarta Sans, bundled (`@fontsource-variable/plus-jakarta-sans`, imported in
 * `main.tsx`), so the app looks the same everywhere and offline.
 */
const FONT =
  "'Plus Jakarta Sans Variable', -apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif";

const config = defineConfig({
  theme: {
    tokens: {
      fonts: {
        heading: { value: FONT },
        body: { value: FONT },
      },
      colors: {
        red: {
          50: { value: '#fcf3f2' },
          100: { value: '#fae4e3' },
          200: { value: '#f7cdcb' },
          300: { value: '#f2aba8' },
          400: { value: '#ea7d77' },
          500: { value: '#df5a4e' },
          600: { value: '#b32b1e' },
          700: { value: '#7e1e15' },
          800: { value: '#451410' },
          900: { value: '#2a0e0c' },
          950: { value: '#1d0a09' },
        },
        orange: {
          50: { value: '#fcf8ee' },
          100: { value: '#fcf3dc' },
          200: { value: '#fae8bb' },
          300: { value: '#f8db91' },
          400: { value: '#f3ca5d' },
          500: { value: '#f4bc2e' },
          600: { value: '#f3ac03' },
          700: { value: '#734d00' },
          800: { value: '#583900' },
          900: { value: '#2f1c00' },
          950: { value: '#1b0f01' },
        },
        yellow: {
          50: { value: '#fffcea' },
          100: { value: '#fff8c9' },
          200: { value: '#ffef98' },
          300: { value: '#e8c842' },
          400: { value: '#e3b72f' },
          500: { value: '#d6a018' },
          600: { value: '#b97c16' },
          700: { value: '#7a4b12' },
          800: { value: '#693a17' },
          900: { value: '#3f1f0b' },
          950: { value: '#271307' },
        },
        green: {
          50: { value: '#f1fdf4' },
          100: { value: '#dffbe7' },
          200: { value: '#c1f5d0' },
          300: { value: '#93ecac' },
          400: { value: '#6dd986' },
          500: { value: '#59bf69' },
          600: { value: '#238f3b' },
          700: { value: '#195d2a' },
          800: { value: '#164323' },
          900: { value: '#082512' },
          950: { value: '#05180c' },
        },
        teal: {
          50: { value: '#eefefa' },
          100: { value: '#ccfff4' },
          200: { value: '#9affeb' },
          300: { value: '#73f6e0' },
          400: { value: '#60e6d2' },
          500: { value: '#4ad3c1' },
          600: { value: '#23bcad' },
          700: { value: '#005e56' },
          800: { value: '#004341' },
          900: { value: '#002726' },
          950: { value: '#001716' },
        },
        blue: {
          50: { value: '#eff6fd' },
          100: { value: '#dcecfb' },
          200: { value: '#c2dffa' },
          300: { value: '#a9d4fa' },
          400: { value: '#65b0f2' },
          500: { value: '#3a93ee' },
          600: { value: '#1679e4' },
          700: { value: '#004695' },
          800: { value: '#11396e' },
          900: { value: '#102344' },
          950: { value: '#0a162a' },
        },
        cyan: {
          50: { value: '#f2fcfd' },
          100: { value: '#ddf6f9' },
          200: { value: '#c1edf2' },
          300: { value: '#9ce0ea' },
          400: { value: '#7ccbdb' },
          500: { value: '#69afc1' },
          600: { value: '#538c9f' },
          700: { value: '#345966' },
          800: { value: '#273f49' },
          900: { value: '#172931' },
          950: { value: '#0e1a1f' },
        },
        purple: {
          50: { value: '#f9f6fc' },
          100: { value: '#f1eaf8' },
          200: { value: '#e5d9f2' },
          300: { value: '#d1bce8' },
          400: { value: '#b594da' },
          500: { value: '#9b70cc' },
          600: { value: '#855abc' },
          700: { value: '#5a3a82' },
          800: { value: '#422a5b' },
          900: { value: '#291840' },
          950: { value: '#160b23' },
        },
        pink: {
          50: { value: '#faf3f7' },
          100: { value: '#f6eaf1' },
          200: { value: '#f0d5e4' },
          300: { value: '#e6b4ce' },
          400: { value: '#d88ab0' },
          500: { value: '#cc6e96' },
          600: { value: '#bb597a' },
          700: { value: '#8b3f56' },
          800: { value: '#5c2837' },
          900: { value: '#391721' },
          950: { value: '#240e15' },
        },
      },
    },
    semanticTokens: {
      colors: {
        // The picked orange and teal are too light for white text; black reads on both.
        // Dark mode shows the picked orange too (Chakra's uses its lighter 500 there).
        orange: {
          solid: { value: '{colors.orange.600}' },
          contrast: { value: '{colors.black}' },
        },
        teal: {
          contrast: { value: '{colors.black}' },
        },
      },
    },
  },
});

export const system = createSystem(defaultConfig, config);
