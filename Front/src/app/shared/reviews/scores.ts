/** Scores of the reviews (F015): hundredths of a point on their own scale, tenths out of 10. */

export type ReviewSource = 'site' | 'airbnb' | 'booking' | 'google';

/** Sources in the order shown, with their name in both languages. */
export const REVIEW_SOURCES: readonly { value: ReviewSource; fr: string; en: string }[] = [
  { value: 'site', fr: 'Site', en: 'This site' },
  { value: 'airbnb', fr: 'Airbnb', en: 'Airbnb' },
  { value: 'booking', fr: 'Booking', en: 'Booking' },
  { value: 'google', fr: 'Google', en: 'Google' },
];

export function sourceName(source: ReviewSource, lang: 'fr' | 'en' = 'fr'): string {
  return REVIEW_SOURCES.find((entry) => entry.value === source)?.[lang] ?? source;
}

function decimal(value: number, digits: number, lang: 'fr' | 'en'): string {
  const text = value.toFixed(digits).replace(/\.?0+$/, '');
  return lang === 'fr' ? text.replace('.', ',') : text;
}

/** 92 → "9,2/10"; 100 → "10/10". */
export function outOfTen(tenths: number, lang: 'fr' | 'en' = 'fr'): string {
  return `${decimal(tenths / 10, 1, lang)}/10`;
}

/** 460 → "4,6", as typed by the owners and shown next to its scale. */
export function scoreText(hundredths: number, lang: 'fr' | 'en' = 'fr'): string {
  return decimal(hundredths / 100, 2, lang);
}

/** "4,6" or "4.6" → 460; `null` if it is not a score. */
export function parseScore(text: string): number | null {
  const match = /^(\d{1,2})(?:[.,](\d{1,2}))?$/.exec(text.trim());
  return match ? Number(match[1]) * 100 + Number((match[2] ?? '').padEnd(2, '0')) : null;
}
