import { THEMES, themeOf, themeStyle } from './themes';

/** `oklch(54.6% 0.245 262.881)` → relative luminance (WCAG), through linear sRGB. */
function luminance(color: string): number {
  const match = /^oklch\(([\d.]+)% ([\d.]+) ([\d.]+)\)$/.exec(color);
  if (!match) {
    throw new Error(`not an oklch colour: ${color}`);
  }
  const [lightness, chroma, hue] = [Number(match[1]) / 100, Number(match[2]), Number(match[3])];
  const a = chroma * Math.cos((hue * Math.PI) / 180);
  const b = chroma * Math.sin((hue * Math.PI) / 180);
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const clamp = (value: number) => Math.min(1, Math.max(0, value));
  const red = clamp(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s);
  const green = clamp(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s);
  const blue = clamp(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s);
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

function contrast(first: string, second: string): number {
  const [light, dark] = [luminance(first), luminance(second)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

const WHITE = 'oklch(100% 0 0)';

/** Every text colour on the backgrounds it is written on, by the blocks and the components. */
const PAIRS: [text: string, background: string][] = [
  ['foreground', 'background'],
  ['foreground', 'muted'],
  ['card-foreground', 'card'],
  ['popover-foreground', 'popover'],
  ['primary-foreground', 'primary'],
  ['primary', 'background'],
  ['secondary-foreground', 'secondary'],
  ['muted-foreground', 'muted'],
  ['muted-foreground', 'background'],
  ['accent-foreground', 'accent'],
  ['destructive', 'background'],
  ['sidebar-foreground', 'sidebar'],
  ['sidebar-primary-foreground', 'sidebar-primary'],
  ['sidebar-accent-foreground', 'sidebar-accent'],
];

describe('F020 themes', () => {
  it('F020-S05 every offered theme passes WCAG AA for its texts', () => {
    const failures = THEMES.flatMap((theme) =>
      PAIRS.map(([text, background]) => ({
        pair: `${theme.code}: ${text} on ${background}`,
        ratio: contrast(theme.colors[text], theme.colors[background]),
      })).filter(({ ratio }) => ratio < 4.5),
    );
    // The destructive button writes white on its colour.
    for (const theme of THEMES) {
      const ratio = contrast(WHITE, theme.colors['destructive']);
      if (ratio < 4.5) {
        failures.push({ pair: `${theme.code}: white on destructive`, ratio });
      }
    }
    expect(failures).toEqual([]);
  });

  it('F020-S06 only light themes', () => {
    for (const theme of THEMES) {
      expect(luminance(theme.colors['background'])).toBeGreaterThan(0.9);
      expect(luminance(theme.colors['foreground'])).toBeLessThan(0.05);
    }
  });

  it('F020-S01 F020-S07 blue first, for any unknown code too, with the codes of the API', () => {
    expect(THEMES.map((theme) => theme.code)).toEqual([
      'blue',
      'green',
      'terracotta',
      'raspberry',
      'violet',
      'stone',
    ]);
    expect(themeOf('dark').code).toBe('blue');
    expect(themeStyle(themeOf('green'))).toContain('--primary: oklch(52.7% 0.154 150.069);');
    expect(new Set(THEMES.map((theme) => Object.keys(theme.colors).join())).size).toBe(1);
  });
});
