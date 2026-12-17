import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { ChannelsPage } from './channels.page';
import { ManagerScreen } from './data-access/channels.api';

const URL = '/api/admin/channel-manager';

const SCREEN: ManagerScreen = {
  service: { name: 'Beds24', panel_url: 'https://beds24.example.test/' },
  trial: false,
  settings: { import_minutes: 5, alert_after_minutes: 30 },
  state: {
    last_import_at: '2027-03-01T10:00:00Z',
    last_sent_at: '2027-03-01T10:00:00Z',
    error: null,
    failing_since: null,
    fallback: false,
    other_bookings: 0,
  },
  platforms: [
    {
      code: 'airbnb',
      name: 'Airbnb',
      status: 'active',
      linked: false,
      price_number: 1,
      upcoming: 0,
      last_departure: null,
      unpriced_nights: 4,
    },
    {
      code: 'booking',
      name: 'Booking',
      status: 'active',
      linked: true,
      price_number: 2,
      upcoming: 2,
      last_departure: '2027-08-14',
      unpriced_nights: 0,
    },
  ],
  to_send: 0,
  stays: [
    {
      platform: 'Booking',
      start: '2027-07-10',
      end: '2027-07-14',
      adults: 2,
      children: 1,
      amount: 52050,
      commission: 9360,
      booked_on: '2027-01-05',
      cancelled: false,
    },
  ],
  events: [{ description: 'Booking relié', author: null, at: '2027-03-01T10:00:00Z' }],
};

describe('F013 platforms page', () => {
  let http: HttpTestingController;
  let harness: RouterTestingHarness;

  async function open(changes: Partial<ManagerScreen> = {}): Promise<void> {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/plateformes', component: ChannelsPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/plateformes');
    http.expectOne(URL).flush({ ...SCREEN, ...changes });
    await settle();
  }

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const platform = (code: string) => page().querySelector(`[data-platform="${code}"]`)!;
  const text = (id: string) => page().querySelector(`[data-testid="${id}"]`)?.textContent ?? '';
  const button = (root: ParentNode, label: string) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === label,
    )!;
  const reloaded = async () => {
    await settle();
    http.expectOne(URL).flush(SCREEN);
    await settle();
  };

  it('F013-S01 F013-S03 shows that all is sent, and the stays with their amounts', async () => {
    await open();
    expect(text('state')).toContain('Tout est à jour');
    expect(text('stays')).toContain('2 adulte(s), 1 enfant(s)');
    expect(text('stays')).toContain('commission');
    expect(platform('airbnb').textContent).toContain('4 nuit(s) ouverte(s) sans prix');
    expect(platform('booking').querySelector('[data-testid="status"]')!.textContent).toContain(
      'reliée à Beds24',
    );

    button(page(), 'Tout renvoyer').click();
    const request = http.expectOne(`${URL}/sync`);
    expect(request.request.body).toEqual({ everything: true });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await reloaded();
  });

  it('F013-S02 says in trial mode that nothing is sent, and links nothing', async () => {
    await open({ trial: true, to_send: 731 });
    expect(text('trial')).toContain('731 nuit(s)');
    expect(button(page(), 'Synchroniser maintenant')).toBeUndefined();
    expect(page().querySelector('[name="price-number"]')).toBeNull();
  });

  it('F013 says that nothing is sent while no platform is linked', async () => {
    await open({
      platforms: SCREEN.platforms.map((platform) => ({ ...platform, linked: false })),
    });
    expect(text('none-linked')).toContain('Aucune plateforme');
    expect(button(page(), 'Synchroniser maintenant')).toBeUndefined();
  });

  it('F013-S04 shows the outage and the way around it', async () => {
    await open({
      state: {
        ...SCREEN.state,
        error: 'le service ne répond pas',
        failing_since: '2027-03-01T09:00:00Z',
        fallback: true,
      },
    });
    expect(text('outage')).toContain('le service ne répond pas');
    expect(text('outage')).toContain('lues avec iCal');
  });

  it('F013-S06 stops a platform after showing its stays to come', async () => {
    await open();
    button(platform('booking'), 'Arrêter Booking').click();
    await settle();
    const dialog = document.querySelector('hlm-alert-dialog-content')!;
    expect(dialog.textContent).toContain('2 séjour(s) à venir');
    expect(dialog.textContent).toContain('dernier départ');
    http.expectNone(`${URL}/platforms/booking/retire`);
    button(dialog, 'Arrêter').click();
    await settle();
    http
      .expectOne(`${URL}/platforms/booking/retire`)
      .flush(null, { status: 204, statusText: 'No Content' });
    await reloaded();
  });

  it('F013-S08 lists the stays the service does not have before linking', async () => {
    await open();
    const link = `${URL}/platforms/airbnb/link`;
    button(platform('airbnb'), 'Relier à Beds24').click();
    let request = http.expectOne(link);
    expect(request.request.body).toEqual({ price_number: 1, confirmed: false });
    request.flush({ linked: false, unknown: [{ start: '2027-07-20', end: '2027-07-22' }] });
    await reloaded();
    expect(platform('airbnb').textContent).not.toContain('Enregistré.');
    const dialog = document.querySelector('hlm-alert-dialog-content')!;
    expect(dialog.textContent).toContain('ne connaît pas ces séjours');
    button(dialog, 'Relier').click();
    await settle();
    request = http.expectOne(link);
    expect(request.request.body).toEqual({ price_number: 1, confirmed: true });
    request.flush({ linked: true, unknown: [] });
    await reloaded();
    expect(platform('airbnb').textContent).toContain('Enregistré.');
  });
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve));
  await TestBed.inject(ApplicationRef).whenStable();
}
