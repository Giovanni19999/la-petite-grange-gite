import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { vi } from 'vitest';

import { smsCount } from './data-access/sms-count';
import { MessageTemplate, describeMoment } from './data-access/templates.api';
import { TemplatesPage, momentFrom } from './templates.page';

const URL = '/api/admin/templates';

const TEMPLATES: MessageTemplate[] = [
  {
    code: 'booking_confirmed',
    name: 'Réservation confirmée',
    recipient: 'guest',
    moment: { kind: 'event', days: 0, time: 0 },
    active: true,
    system: true,
    variables: [{ name: 'voyageur.prenom', label: 'Prénom du voyageur' }],
    texts: [
      { channel: 'email', lang: 'en', subject: 'Confirmed', body: '<p>Hello</p>', changed: false },
      {
        channel: 'email',
        lang: 'fr',
        subject: 'Confirmée',
        body: '<p>Bonjour</p>',
        changed: false,
      },
      { channel: 'sms', lang: 'en', subject: '', body: '', changed: false },
      { channel: 'sms', lang: 'fr', subject: '', body: 'Réservation confirmée', changed: true },
    ],
  },
  {
    code: 'practical_info',
    name: 'Infos pratiques',
    recipient: 'guest',
    moment: { kind: 'before_arrival', days: 2, time: 600 },
    active: true,
    system: true,
    variables: [{ name: 'voyageur.prenom', label: 'Prénom du voyageur' }],
    texts: [
      { channel: 'email', lang: 'fr', subject: 'Infos', body: '<p>Accès</p>', changed: false },
      { channel: 'sms', lang: 'fr', subject: '', body: 'Bonjour', changed: false },
    ],
  },
];

describe('F007 SMS counter', () => {
  it('counts GSM-7 and Unicode SMS', () => {
    expect(smsCount('')).toEqual({ length: 0, unicode: false, segments: 0 });
    expect(smsCount('a'.repeat(160))).toEqual({ length: 160, unicode: false, segments: 1 });
    expect(smsCount('a'.repeat(161)).segments).toBe(2);
    expect(smsCount('€').length).toBe(2);
    // "é" is GSM-7, "ê" is not.
    expect(smsCount('é').unicode).toBe(false);
    const unicode = smsCount(`ê${'a'.repeat(169)}`);
    expect(unicode).toEqual({ length: 170, unicode: true, segments: 3 });
  });
});

describe('F016 moments', () => {
  it('describes and reads the moments', () => {
    expect(describeMoment({ kind: 'before_arrival', days: 2, time: 600 })).toBe(
      "2 jours avant l'arrivée à 10:00",
    );
    expect(describeMoment({ kind: 'after_departure', days: 1, time: 600 })).toBe(
      '1 jour après le départ à 10:00',
    );
    expect(describeMoment({ kind: 'manual', days: 0, time: 0 })).toBe('À la main');
    expect(
      momentFrom({ name: 'x', kind: 'before_arrival', days: 'x', time: 0, active: true }),
    ).toBe('Nombre de jours : un nombre entier.');
    expect(
      momentFrom({ name: 'x', kind: 'after_departure', days: '3', time: 540, active: true }),
    ).toEqual({ kind: 'after_departure', days: 3, time: 540 });
  });
});

describe('F007 F016 templates page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/modeles', component: TemplatesPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/modeles');
    http.expectOne(URL).flush(TEMPLATES);
    await settle();
  });

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const button = (text: string) =>
    Array.from(page().querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === text,
    )!;

  it('F007-S12 saves an SMS with a variable and shows the refusals of the API', async () => {
    button('SMS').click();
    await settle();
    const sms = page().querySelector<HTMLTextAreaElement>('[name="sms"]')!;
    expect(sms.value).toBe('Réservation confirmée');
    button('Prénom du voyageur').click();
    await settle();
    expect(sms.value).toBe('Réservation confirmée {{ voyageur.prenom }}');
    expect(page().querySelector('[data-testid="sms-count"]')!.textContent).toContain('1 SMS');
    expect(button("Rétablir le texte d'origine")).toBeDefined();

    button('Valider').click();
    await settle();
    const request = http.expectOne(`${URL}/booking_confirmed/sms/fr`);
    expect(request.request.body).toEqual({
      subject: '',
      body: 'Réservation confirmée {{ voyageur.prenom }}',
    });
    request.flush(
      {
        error: {
          code: 'invalid_content',
          message: 'Contenu invalide',
          details: ['variable inconnue : voyageur.prenon'],
        },
      },
      { status: 422, statusText: 'Unprocessable Entity' },
    );
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain(
      'variable inconnue : voyageur.prenon',
    );
  });

  it('F007-S13 switches to the English text and previews it', async () => {
    button('Anglais').click();
    await settle();
    expect(page().querySelector<HTMLInputElement>('[name="subject"]')!.value).toBe('Confirmed');
    button('Aperçu').click();
    await settle();
    const request = http.expectOne(`${URL}/preview`);
    expect(request.request.body).toEqual({
      code: 'booking_confirmed',
      channel: 'email',
      lang: 'en',
      subject: 'Confirmed',
      body: '<p>Hello</p>',
    });
    request.flush({ subject: 'Confirmed', html: '<p>Hello</p>', text: 'Hello' });
    await settle();
    expect(page().querySelector('[data-testid="preview"] iframe')).not.toBeNull();
  });

  it('F016-S04 F016-S09 changes when a scheduled template is sent, or switches it off', async () => {
    page().querySelector<HTMLButtonElement>('[data-template="practical_info"]')!.click();
    await settle();
    const days = page().querySelector<HTMLInputElement>('[name="days"]')!;
    expect(days.value).toBe('2');
    days.value = '3';
    days.dispatchEvent(new Event('input'));
    page().querySelector<HTMLInputElement>('[name="active"]')!.click();
    await settle();
    button('Valider les réglages').click();
    await settle();
    const request = http.expectOne(`${URL}/practical_info`);
    expect(request.request.body).toEqual({
      name: 'Infos pratiques',
      moment: { kind: 'before_arrival', days: 3, time: 600 },
      active: false,
    });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne(URL).flush(TEMPLATES);
    await settle();
  });

  it('F016-S01 lists the versions and goes back to one', async () => {
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
    const details = page().querySelector('details')!;
    details.dispatchEvent(new Event('toggle'));
    await settle();
    http.expectOne(`${URL}/booking_confirmed/email/fr/versions`).flush([
      {
        id: 4,
        subject: 'Avant',
        body: '<p>Ancien texte</p>',
        saved_at: '2027-03-01T10:00:00Z',
        author: 'proprio@example.test',
      },
    ]);
    await settle();
    expect(page().querySelector('[data-testid="versions"]')!.textContent).toContain('Ancien texte');
    button('Revenir à cette version').click();
    await settle();
    http
      .expectOne(`${URL}/versions/4/restore`)
      .flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    http.expectOne(URL).flush(TEMPLATES);
    await settle();
    http.expectOne(`${URL}/booking_confirmed/email/fr/versions`).flush([]);
    await settle();
    confirm.mockRestore();
  });

  it('F016-S08 creates an owners template', async () => {
    button('Nouveau modèle').click();
    await settle();
    const name = page().querySelector<HTMLInputElement>('[name="newName"]')!;
    name.value = 'Code de la boîte à clés';
    button('Créer le modèle').click();
    await settle();
    const request = http.expectOne(URL);
    expect(request.request.method).toBe('POST');
    expect(request.request.body).toEqual({
      name: 'Code de la boîte à clés',
      recipient: 'guest',
      moment: { kind: 'before_arrival', days: 1, time: 600 },
      active: true,
    });
    request.flush({ code: 'custom-abc' }, { status: 201, statusText: 'Created' });
    await settle();
    http.expectOne(URL).flush(TEMPLATES);
    await settle();
  });
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve));
  await TestBed.inject(ApplicationRef).whenStable();
}
