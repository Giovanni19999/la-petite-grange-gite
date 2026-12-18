import { IsoDate, addDays } from '../../../../shared/dates/dates';

/** Cents → "1 235 €": the figures are rounded to the euro when shown. */
export function wholeEuros(cents: number): string {
  return new Intl.NumberFormat('fr-FR', {
    style: 'currency',
    currency: 'EUR',
    maximumFractionDigits: 0,
  }).format(cents / 100);
}

/** Basis points → "66,7 %". */
export function percent(bp: number): string {
  return `${(bp / 100).toLocaleString('fr-FR', { maximumFractionDigits: 1 })} %`;
}

/** Tenths → "3,5". */
export function tenths(value: number): string {
  return (value / 10).toLocaleString('fr-FR', { maximumFractionDigits: 1 });
}

/** Difference with the year before: "+12 %", in points for a rate; `null` if not comparable. */
export function difference(
  now: number | null,
  before: number | null | undefined,
  kind: 'rate' | 'amount',
): string | null {
  if (now === null || before === null || before === undefined) {
    return null;
  }
  const signed = (value: number, unit: string) =>
    `${value > 0 ? '+' : value < 0 ? '−' : ''}${Math.abs(value).toLocaleString('fr-FR', {
      maximumFractionDigits: 1,
    })} ${unit}`;
  if (kind === 'rate') {
    return signed(Math.round((now - before) / 10) / 10, 'points');
  }
  return before === 0 ? null : signed(Math.round(((now - before) * 100) / before), '%');
}

export interface Preset {
  label: string;
  from: IsoDate;
  to: IsoDate;
}

function monthEnd(year: number, month: number): IsoDate {
  return new Date(Date.UTC(year, month, 0)).toISOString().slice(0, 10);
}

/** Periods proposed on a given day. */
export function presets(today: IsoDate): Preset[] {
  const [year, month] = [Number(today.slice(0, 4)), Number(today.slice(5, 7))];
  const start = `${today.slice(0, 7)}-01`;
  // The last 12 whole months end with the month before this one.
  return [
    { label: 'Ce mois-ci', from: start, to: monthEnd(year, month) },
    { label: 'Cette année', from: `${year}-01-01`, to: `${year}-12-31` },
    { label: 'Depuis le 1er janvier', from: `${year}-01-01`, to: today },
    { label: 'Année dernière', from: `${year - 1}-01-01`, to: `${year - 1}-12-31` },
    {
      label: '12 derniers mois',
      from: `${year - 1}-${today.slice(5, 7)}-01`,
      to: addDays(start, -1),
    },
  ];
}
