import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { Figures, KeptData, PeriodReport, Report } from './data-access/statistics.api';
import { difference, presets, wholeEuros } from './data-access/statistics-format';
import { StatisticsPage } from './statistics.page';
import { scaleTop } from './ui/month-chart';

const URL = '/api/admin/statistics';

const FIGURES: Figures = {
  open_nights: 21,
  closed_nights: 5,
  private_nights: 4,
  rented_nights: 14,
  occupancy_bp: 6_667,
  gross: 110_000,
  net: 100_700,
  net_estimated: false,
  average_night: 10_000,
  per_open_night: 5_238,
  unpriced_nights: 0,
  planned_gross: 0,
  planned_net: 0,
  stays: 2,
  average_length: 35,
  average_guests: 25,
  average_lead_days: 30,
  cancelled: 1,
  cancellation_bp: 3_333,
  kept_after_cancellation: 10_000,
  abandoned: 0,
  known_guests: 1,
  returning_guests: 1,
};

function period(year: number, changes: Partial<Figures> = {}): PeriodReport {
  const figures = { ...FIGURES, ...changes };
  return {
    from: `${year}-07-01`,
    to: `${year}-07-31`,
    figures,
    channels: [
      { code: 'direct', name: 'Site', figures: { ...figures, gross: 50_000, net: 50_000 } },
      {
        code: 'airbnb',
        name: 'Airbnb',
        figures: { ...figures, gross: 60_000, net: 50_700, net_estimated: true },
      },
    ],
    months: [{ from: `${year}-07-01`, to: `${year}-07-31`, figures }],
    countries: [{ name: 'France', stays: 1 }],
    reviews: [{ source: 'airbnb', average: 92, count: 3 }],
  };
}

const REPORT: Report = {
  current: period(2027),
  previous: period(2026, { gross: 100_000, occupancy_bp: 5_000 }),
  ongoing: true,
};

const KEPT: KeptData = {
  history: [{ channel: 'airbnb', stays: 12, first: '2024-05-01', last: '2025-09-30' }],
  retention_years: 5,
};

describe('F018 statistics page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/statistiques', component: StatisticsPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/statistiques');
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  /** Text with ordinary spaces: the numbers use narrow ones. */
  const text = (selector: string) =>
    page().querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
  /** Cells of the first row found, with ordinary spaces. */
  const cells = (selector: string) =>
    Array.from(page().querySelector(selector)!.querySelectorAll('th, td')).map((cell) =>
      cell.textContent!.replace(/\s+/g, ' ').trim(),
    );
  const field = (name: string) => page().querySelector<HTMLInputElement>(`[name="${name}"]`)!;
  const button = (label: string, root: ParentNode = page()) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === label,
    )!;
  const submit = async (label: string) => {
    page()
      .querySelector<HTMLButtonElement>(`form[aria-label="${label}"] button[type="submit"]`)!
      .click();
    await settle();
  };

  async function settle() {
    await new Promise((resolve) => setTimeout(resolve));
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }

  async function answer(report: Report = REPORT) {
    const request = http.expectOne((candidate) => candidate.url === URL);
    request.flush(report);
    await settle();
    return request.request.params;
  }

  async function open(report: Report = REPORT) {
    http.expectOne(`${URL}/history`).flush(KEPT);
    return answer(report);
  }

  it('F018-S01 F018-S05 F018-S10 shows the figures beside those of the year before', async () => {
    await open();
    expect(text('[data-figure="occupancy"]')).toContain('66,7 %');
    expect(text('[data-figure="occupancy"]')).toContain('+16,7 points (50 % un an avant)');
    expect(text('[data-figure="occupancy"]')).toContain('14 nuit(s) sur 21 ouvertes, 4 privée(s)');
    expect(text('[data-figure="gross"]')).toContain('1 100 € +10 % (1 000 € un an avant)');
    expect(text('[data-testid="comparison"]')).toContain('01/07/2026 au 31/07/2026');
    expect(text('[data-testid="comparison"]')).toContain('nuits à venir');
    expect(text('[data-figure="cancelled"]')).toContain('33,3 % des réservations, 100 € gardés');
    expect(text('[data-source="airbnb"]')).toContain('9,2/10');
    expect(page().querySelector('[data-testid="unpriced"]')).toBeNull();
  });

  it('F018-S05 says when there is nothing to compare with', async () => {
    await open({ ...REPORT, previous: null });
    expect(text('[data-testid="comparison"]')).toContain('aucun séjour connu un an avant');
    expect(page().querySelector('[data-testid="before"]')).toBeNull();
    expect(page().querySelector('[data-testid="legend"]')).toBeNull();
  });

  it('F018-S04 shows each channel with its commission', async () => {
    await open();
    expect(cells('[data-channel="airbnb"]').slice(3, 7)).toEqual([
      '600 €',
      '54,5 %',
      '93 € (estimé)',
      '507 €',
    ]);
    expect(cells('[data-channel="direct"]').slice(3, 5)).toEqual(['500 €', '45,5 %']);
  });

  it('F018-S08 says which amounts are unknown', async () => {
    const figures = { unpriced_nights: 3, planned_gross: 39_000, planned_net: 33_000 };
    await open({ ...REPORT, current: period(2027, figures) });
    const note = text('[data-testid="unpriced"]');
    expect(note).toContain('3 nuit(s)');
    expect(note).toContain('Prévu à vos prix : 390 € affichés, 330 € touchés');
  });

  it('F018-S12 changes the period and the channel, and exports the period', async () => {
    await open();
    button('Année dernière').click();
    const year = Number((await answer()).get('from')!.slice(0, 4));
    expect(text('[aria-pressed="true"]')).toBe('Année dernière');
    const links = Array.from(page().querySelectorAll('a[download]')).map((link) =>
      link.getAttribute('href'),
    );
    expect(links).toContain(`${URL}/stays.csv?from=${year}-01-01&to=${year}-12-31`);

    const channel = page().querySelector<HTMLSelectElement>('[name="channel"]')!;
    channel.value = 'airbnb';
    channel.dispatchEvent(new Event('change'));
    expect((await answer()).get('channel')).toBe('airbnb');

    field('from').value = '2027-08-01';
    field('to').value = '2027-07-01';
    await submit('Période au choix');
    expect(text('[role="alert"]')).toContain('le premier puis le dernier jour');
  });

  it('F018-S05 reads a month of the chart and of the table', async () => {
    await open();
    page().querySelector<HTMLButtonElement>('[data-month="2027-07-01"]')!.click();
    await settle();
    expect(text('[data-testid="readout"]')).toBe('66,7 % en juillet 2027, 50 % un an avant');
    expect(cells('[data-testid="months"] tbody tr').slice(0, 4)).toEqual([
      'juillet 2027',
      '14',
      '66,7 %',
      '1 100 €',
    ]);
  });

  it('F018-S06 F018-S11 imports a history file or shows its mistakes', async () => {
    await open();
    expect(text('[data-testid="history"]')).toContain('Airbnb : 12 séjour(s)');
    const file = new File(['Plateforme;Arrivée;Départ'], 'historique.csv');
    Object.defineProperty(field('history'), 'files', { value: [file], configurable: true });
    await submit('Historique');
    const refused = http.expectOne({ method: 'POST', url: `${URL}/history` });
    expect(refused.request.body).toBe(file);
    refused.flush(
      { error: { code: 'invalid', message: 'x', details: ['ligne 3 : départ illisible'] } },
      { status: 422, statusText: 'Unprocessable Entity' },
    );
    await settle();
    expect(text('[data-testid="history-errors"]')).toContain("Rien n'a été enregistré.");
    expect(text('[data-testid="history-errors"]')).toContain('ligne 3');

    await submit('Historique');
    http.expectOne({ method: 'POST', url: `${URL}/history` }).flush({ added: 2, updated: 1 });
    await settle();
    http.expectOne({ method: 'GET', url: `${URL}/history` }).flush(KEPT);
    await answer();
    expect(page().textContent).toContain('2 séjour(s) ajouté(s), 1 déjà connu(s)');
    expect(page().querySelector('[data-testid="history-errors"]')).toBeNull();
  });

  it('F018-S07 confirms a shorter retention before erasing', async () => {
    await open();
    field('years').value = '12';
    await submit('Données des voyageurs');
    expect(page().textContent).toContain('de 1 à 10.');
    field('years').value = '3';
    await submit('Données des voyageurs');
    http.expectNone(`${URL}/retention`);
    const dialog = document.querySelector('hlm-alert-dialog-content')!;
    expect(dialog.textContent).toContain('plus de 3 an(s)');
    button('Effacer après ce délai', dialog).click();
    await settle();
    const request = http.expectOne({ method: 'PUT', url: `${URL}/retention` });
    expect(request.request.body).toEqual({ years: 3 });
    request.flush(null);
    await settle();
    http.expectOne(`${URL}/history`).flush({ ...KEPT, retention_years: 3 });
    await answer();
  });

  it('F018-S05 proposes periods and writes differences', async () => {
    await open();
    const on = presets('2028-03-10');
    expect(on[0]).toEqual({ label: 'Ce mois-ci', from: '2028-03-01', to: '2028-03-31' });
    expect(on[4]).toEqual({ label: '12 derniers mois', from: '2027-03-01', to: '2028-02-29' });
    expect(difference(90, 100, 'amount')).toBe('−10 %');
    expect(difference(90, 0, 'amount')).toBeNull();
    expect(wholeEuros(123_450).replace(/\s/g, ' ')).toBe('1 235 €');
    expect([0, 700, 1_200, 60_000].map(scaleTop)).toEqual([0, 800, 2_000, 60_000]);
  });
});
