/**
 * Light themes of the site (F020, ADR-0028), built from steps of the Tailwind palette: a neutral
 * base and a primary colour dark enough for its light text. Their contrast is tested.
 */

/** Steps of the Tailwind palette used by the themes (`tailwindcss/theme.css`). */
const PALETTE = {
  slate: {
    50: 'oklch(98.4% 0.003 247.858)',
    100: 'oklch(96.8% 0.007 247.896)',
    200: 'oklch(92.9% 0.013 255.508)',
    500: 'oklch(55.4% 0.046 257.417)',
    600: 'oklch(44.6% 0.043 257.281)',
    700: 'oklch(37.2% 0.044 257.287)',
    800: 'oklch(27.9% 0.041 260.031)',
    900: 'oklch(20.8% 0.042 265.755)',
    950: 'oklch(12.9% 0.042 264.695)',
  },
  stone: {
    50: 'oklch(98.5% 0.001 106.423)',
    100: 'oklch(97% 0.001 106.424)',
    200: 'oklch(92.3% 0.003 48.717)',
    500: 'oklch(55.3% 0.013 58.071)',
    600: 'oklch(44.4% 0.011 73.639)',
    700: 'oklch(37.4% 0.01 67.558)',
    800: 'oklch(26.8% 0.007 34.298)',
    900: 'oklch(21.6% 0.006 56.043)',
    950: 'oklch(14.7% 0.004 49.25)',
  },
  blue: {
    50: 'oklch(97% 0.014 254.604)',
    500: 'oklch(62.3% 0.214 259.815)',
    600: 'oklch(54.6% 0.245 262.881)',
  },
  green: {
    50: 'oklch(98.2% 0.018 155.826)',
    500: 'oklch(72.3% 0.219 149.579)',
    700: 'oklch(52.7% 0.154 150.069)',
  },
  orange: {
    50: 'oklch(98% 0.016 73.684)',
    500: 'oklch(70.5% 0.213 47.604)',
    700: 'oklch(55.3% 0.195 38.402)',
  },
  rose: {
    50: 'oklch(96.9% 0.015 12.422)',
    500: 'oklch(64.5% 0.246 16.439)',
    700: 'oklch(51.4% 0.222 16.935)',
  },
  violet: {
    50: 'oklch(96.9% 0.016 293.756)',
    500: 'oklch(60.6% 0.25 292.717)',
    600: 'oklch(54.1% 0.281 293.009)',
  },
  red: {
    600: 'oklch(57.7% 0.245 27.325)',
  },
} as const;

type Neutral = 'slate' | 'stone';
type Accent = 'blue' | 'green' | 'orange' | 'rose' | 'violet' | 'stone';

/** Code of a theme, as the API stores it. */
export type ThemeCode = 'blue' | 'green' | 'terracotta' | 'raspberry' | 'violet' | 'stone';

export interface Theme {
  code: ThemeCode;
  label: string;
  /** CSS variables of spartan/ui, by name without `--`. */
  colors: Record<string, string>;
}

function theme(
  code: ThemeCode,
  label: string,
  neutral: Neutral,
  accent: Accent,
  primary: '600' | '700' | '800',
): Theme {
  const base = PALETTE[neutral];
  const color = PALETTE[accent] as Record<string, string>;
  const ring = color['500'];
  return {
    code,
    label,
    colors: {
      background: 'oklch(100% 0 0)',
      foreground: base[950],
      card: 'oklch(100% 0 0)',
      'card-foreground': base[950],
      popover: 'oklch(100% 0 0)',
      'popover-foreground': base[950],
      primary: color[primary],
      'primary-foreground': color['50'],
      secondary: base[100],
      'secondary-foreground': base[900],
      muted: base[100],
      // 500 is below AA on the muted background: 600.
      'muted-foreground': base[600],
      accent: base[100],
      'accent-foreground': base[900],
      destructive: PALETTE.red[600],
      border: base[200],
      input: base[200],
      ring,
      sidebar: base[50],
      'sidebar-foreground': base[950],
      'sidebar-primary': color[primary],
      'sidebar-primary-foreground': color['50'],
      'sidebar-accent': base[100],
      'sidebar-accent-foreground': base[900],
      'sidebar-border': base[200],
      'sidebar-ring': ring,
    },
  };
}

/** Offered themes, the original one first (same codes as the API). */
export const THEMES: readonly Theme[] = [
  theme('blue', 'Bleu', 'slate', 'blue', '600'),
  theme('green', 'Vert sapin', 'stone', 'green', '700'),
  theme('terracotta', 'Terracotta', 'stone', 'orange', '700'),
  theme('raspberry', 'Framboise', 'stone', 'rose', '700'),
  theme('violet', 'Violet', 'slate', 'violet', '600'),
  theme('stone', 'Pierre', 'stone', 'stone', '800'),
];

export const ORIGINAL_THEME = THEMES[0];

/** The theme of a code; the original one for an unknown code. */
export function themeOf(code: string): Theme {
  return THEMES.find((candidate) => candidate.code === code) ?? ORIGINAL_THEME;
}

/** Value of a `style` attribute declaring the variables of a theme. */
export function themeStyle(theme: Theme): string {
  return Object.entries(theme.colors)
    .map(([name, value]) => `--${name}: ${value};`)
    .join(' ');
}
