import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { IcalScreen } from './data-access/ical.api';
import { IcalPage } from './ical.page';

const URL = '/api/admin/ical';

const SCREEN: IcalScreen = {
  settings: { poll_minutes: 15, alert_after_minutes: 120 },
  feeds: [
    {
      code: 'airbnb',
      name: 'Airbnb',
      import_url: 'https://www.airbnb.test/calendar/ical/1.ics',
      export_url: 'https://gite.example.test/api/ical/abc.ics',
      last_attempt_at: '2027-03-01T10:00:00Z',
      last_success_at: '2027-03-01T10:00:00Z',
      error: null,
      failing_since: null,
      stays_read: 1,
      linked: false,
      status: 'active',
    },
    {
      code: 'booking',
      name: 'Booking',
      import_url: 'https://booking.test/ical',
      export_url: 'https://gite.example.test/api/ical/def.ics',
      last_attempt_at: '2027-03-01T10:00:00Z',
      last_success_at: null,
      error: 'ce lien ne donne pas un calendrier iCal',
      failing_since: '2027-03-01T10:00:00Z',
      stays_read: 0,
      linked: true,
      status: 'active',
    },
  ],
  stays: [
    {
      platform: 'Airbnb',
      start: '2027-07-10',
      end: '2027-07-14',
      first_seen_at: '2027-03-01T10:00:00Z',
      conflict: true,
    },
  ],
};

describe('F014 iCal calendars page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/calendriers', component: IcalPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/calendriers');
    http.expectOne(URL).flush(SCREEN);
    await settle();
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const feed = (code: string) => page().querySelector(`[data-feed="${code}"]`)!;
  const button = (root: Element, text: string) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === text,
    )!;

  it('F014-S06 F014-S07 shows each platform state, its export link and the conflicts', () => {
    expect(feed('airbnb').querySelector('[data-testid="state"]')!.textContent).toContain(
      '1 séjour(s)',
    );
    expect(feed('booking').querySelector('[data-testid="state"]')!.textContent).toContain(
      'ce lien ne donne pas un calendrier iCal',
    );
    expect(feed('airbnb').querySelector<HTMLInputElement>('input[readonly]')!.value).toBe(
      'https://gite.example.test/api/ical/abc.ics',
    );
    expect(page().querySelector('[data-testid="stays"]')!.textContent).toContain('conflit');
    expect(feed('airbnb').querySelector('[data-testid="managed"]')).toBeNull();
    expect(feed('booking').querySelector('[data-testid="managed"]')!.textContent).toContain(
      'Reliée au channel manager',
    );
  });

  it('F014-S01 saves a platform link and reads the calendars on demand', async () => {
    const input = feed('booking').querySelector<HTMLInputElement>('[name="import"]')!;
    input.value = 'https://admin.booking.test/ical/1.ics';
    button(feed('booking'), 'Valider').click();
    await settle();
    const request = http.expectOne(`${URL}/feeds/booking`);
    expect(request.request.body).toEqual({ import_url: 'https://admin.booking.test/ical/1.ics' });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne(URL).flush(SCREEN);
    await settle();
    expect(feed('booking').textContent).toContain('Lien enregistré.');

    button(page(), 'Synchroniser maintenant').click();
    await settle();
    http.expectOne(`${URL}/sync`).flush([
      { platform: 'Airbnb', stays: 2, error: null },
      { platform: 'Booking', stays: null, error: 'adresse injoignable' },
    ]);
    await settle();
    http.expectOne(URL).flush(SCREEN);
    await settle();
    const results = page().querySelector('[data-testid="sync-results"]')!.textContent!;
    expect(results).toContain('Airbnb : 2 séjour(s) lu(s)');
    expect(results).toContain('Booking : échec, adresse injoignable');
  });
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve));
  await TestBed.inject(ApplicationRef).whenStable();
}
