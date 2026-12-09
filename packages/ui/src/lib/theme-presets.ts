/*
 * The colour themes as one-step choices, for the command palette: which one
 * is in use and putting another in place. The Appearance page's own picker
 * (ThemeColors.svelte) adds editing and undo on top of the same colours.
 */

import { setTheme } from './theme';
import { colorMode, hasCustomColors, PALETTES, presetPalette, readPalette, resetColors, setPalette, type ColorMode, type PaletteId } from './theme-colors';

const ROLES = ['background', 'frame', 'surface', 'foreground', 'accent'] as const;

/** The theme the colours in use are, or undefined once they were edited away from every one. */
export function currentPreset(mode: ColorMode = colorMode()): PaletteId | undefined {
  if (!hasCustomColors(mode)) return 'default';
  const palette = readPalette(mode);
  const details = JSON.stringify(palette.details ?? {});
  return PALETTES.find((id) => {
    const preset = presetPalette(id, mode);
    return ROLES.every((role) => preset[role] === palette[role]) && JSON.stringify(preset.details ?? {}) === details;
  });
}

/** Puts theme `id` in place for the light or dark mode on screen. OLED is a dark theme: it turns the app dark first. */
export function usePreset(id: PaletteId): void {
  if (id === 'oled') setTheme('dark');
  const mode = colorMode();
  if (id === 'default') resetColors(mode);
  else setPalette(mode, presetPalette(id, mode));
}
