import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { AdminReview, ReviewDesk } from './data-access/reviews-admin.api';
import { ReviewsPage } from './reviews.page';

const URL = '/api/admin/reviews';

const LEA: AdminReview = {
  id: 7,
  source: 'site',
  booking_id: 3,
  first_name: 'Léa',
  stayed_on: '2027-05-06',
  written_on: '2027-05-08',
  score: 850,
  scale: 10,
  out_of_ten: 85,
  scores: [
    { label: { fr: 'Propreté', en: 'Cleanliness' }, score: 9, counts: true },
    { label: { fr: 'Literie', en: 'Bedding' }, score: 6, counts: false },
  ],
  text: 'Très bon séjour',
  private_text: 'Le robinet fuit',
  lang: 'fr',
  consent: true,
  status: 'waiting',
  refusal_reason: null,
  shown: false,
  reply: null,
  replied_at: null,
};

const TOM: AdminReview = {
  ...LEA,
  id: 8,
  source: 'airbnb',
  booking_id: null,
  first_name: 'Tom',
  score: 460,
  scale: 5,
  out_of_ten: 92,
  scores: [],
  private_text: '',
  consent: false,
  status: 'approved',
  reply: 'Thank you',
};

const DESK: ReviewDesk = {
  reviews: [LEA, TOM],
  criteria: [
    { id: 1, label: { fr: 'Propreté', en: 'Cleanliness' }, counts: true, active: true },
    { id: 6, label: { fr: 'Literie', en: 'Bedding' }, counts: false, active: true },
  ],
  settings: {
    alert_under: 70,
    reminder_days: 3,
    platform_texts: false,
    transparency: { fr: 'Mention', en: 'Notice' },
    rules: { fr: 'Règles', en: 'Rules' },
  },
  ratings: [],
};

describe('F015 reviews page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/avis', component: ReviewsPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/avis');
    await load(DESK);
  });

  afterEach(() => http.verify());

  async function settle(): Promise<void> {
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }
  async function load(desk: ReviewDesk): Promise<void> {
    http.expectOne({ method: 'GET', url: URL }).flush(desk);
    await settle();
  }
  /** Checks the request sent, accepts it and reloads the screen. */
  async function saved(
    method: string,
    path: string,
    body: unknown,
    after: ReviewDesk = DESK,
  ): Promise<void> {
    const request = http.expectOne({ method, url: `${URL}${path}` });
    expect(request.request.body).toEqual(body);
    request.flush(null);
    await settle();
    await load(after);
  }

  const page = () => harness.routeNativeElement as HTMLElement;
  const card = (id: number) => page().querySelector<HTMLElement>(`[data-review="${id}"]`)!;
  const form = (label: string) => page().querySelector<HTMLElement>(`form[aria-label="${label}"]`)!;
  const button = (text: string, root: ParentNode) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === text,
    )!;
  const type = (root: ParentNode, name: string, value: string) => {
    const field = root.querySelector<HTMLInputElement>(`[name="${name}"]`)!;
    field.value = value;
    field.dispatchEvent(new Event('input'));
  };

  it('F015-S02 F015-S04 approves a review, with what stays private', async () => {
    expect(page().querySelector('[data-testid="waiting"]')!.textContent).toContain('1 à modérer');
    expect(card(7).textContent).toContain('Pour vous uniquement');
    expect(card(7).textContent?.replace(/\s+/g, ' ')).toContain('Literie 6/10 (privé)');
    expect(card(7).querySelector('[name="shown"]')).toBeNull();
    button('Approuver', card(7)).click();
    const approved = { ...LEA, status: 'approved' as const };
    await saved(
      'POST',
      '/7/decision',
      { decision: 'approve' },
      { ...DESK, reviews: [approved, TOM] },
    );
    card(7).querySelector<HTMLInputElement>('[name="shown"]')!.click();
    await saved('PUT', '/7/shown', { shown: true });
  });

  it('F015-S05 refuses a review with a reason', async () => {
    button('Refuser', card(7)).click();
    await settle();
    type(card(7), 'reason', 'données personnelles');
    button('Confirmer le refus', card(7)).click();
    await saved('POST', '/7/decision', { decision: 'refuse', reason: 'données personnelles' });
  });

  it('F015-S06 replies to a review, with a copy for the other sites', async () => {
    expect(card(8).textContent).toContain('9,2/10');
    expect(card(8).textContent).toContain('4,6/5');
    expect(button('Copier la réponse', card(8))).toBeDefined();
    type(card(8), 'reply', 'Thank you Tom');
    button('Valider la réponse', card(8)).click();
    await saved('PUT', '/8/reply', { text: 'Thank you Tom' });
  });

  it('F015-S07 cannot show a review without the consent of the guest', async () => {
    button('Approuver', card(7)).click();
    const approved = { ...LEA, status: 'approved' as const, consent: false };
    await saved('POST', '/7/decision', { decision: 'approve' }, { ...DESK, reviews: [approved] });
    expect(card(7).querySelector('[data-testid="no-consent"]')).not.toBeNull();
    expect(card(7).querySelector('[name="shown"]')).toBeNull();
  });

  it('F015-S03 adds a review of a platform', async () => {
    const add = form('Ajouter un avis');
    type(add, 'first_name', 'Ana');
    type(add, 'score', '4,6/5');
    type(add, 'stayed_on', '2026-05-01');
    type(add, 'written_on', '2026-05-04');
    button('Valider', add).click();
    await settle();
    expect(add.querySelector('[role="alert"]')!.textContent).toContain('un nombre');
    type(add, 'score', '4,6');
    button('Valider', add).click();
    await saved('POST', '', {
      source: 'airbnb',
      first_name: 'Ana',
      stayed_on: '2026-05-01',
      written_on: '2026-05-04',
      score: 460,
      scale: 5,
      text: '',
      lang: 'fr',
    });
  });

  it('F015-S09 reorders and adds criteria', async () => {
    const criteria = form('Critères');
    criteria.querySelector<HTMLButtonElement>('[aria-label="Descendre"]')!.click();
    button('Ajouter un critère', criteria).click();
    await settle();
    const last = criteria.querySelectorAll('[data-criterion]')[2];
    const [fr, en] = Array.from(last.querySelectorAll<HTMLInputElement>('input'));
    fr.value = 'Calme';
    fr.dispatchEvent(new Event('input'));
    await settle();
    en.value = 'Quiet';
    en.dispatchEvent(new Event('input'));
    button('Valider', criteria).click();
    await saved('PUT', '/criteria', [
      DESK.criteria[1],
      DESK.criteria[0],
      { id: null, label: { fr: 'Calme', en: 'Quiet' }, active: true, counts: true },
    ]);
  });

  it('F015-S11 saves the ratings of the listings that have a score', async () => {
    const ratings = form('Notes des plateformes');
    type(ratings, 'airbnb-score', '4,8');
    type(ratings, 'airbnb-count', '25');
    button('Valider', ratings).click();
    await saved('PUT', '/ratings', [
      { source: 'airbnb', score: 480, scale: 5, count: 25, url: '' },
    ]);
  });

  it('F015-S12 switches the texts of the platforms on', async () => {
    const settings = form('Réglages des avis');
    settings.querySelector<HTMLInputElement>('[name="platform_texts"]')!.click();
    type(settings, 'alert', '7,5');
    button('Valider', settings).click();
    await saved('PUT', '/settings', { ...DESK.settings, platform_texts: true, alert_under: 75 });
  });

  it('filters the list and deletes a review only once confirmed', async () => {
    const filter = page().querySelector<HTMLSelectElement>('[name="filter-source"]')!;
    filter.value = 'airbnb';
    filter.dispatchEvent(new Event('change'));
    await settle();
    expect(card(7)).toBeNull();
    button('Supprimer', card(8)).click();
    await settle();
    button('Supprimer', document.querySelector('[role="alertdialog"]')!).click();
    http.expectOne({ method: 'DELETE', url: `${URL}/8` }).flush(null);
    await settle();
    await load({ ...DESK, reviews: [LEA] });
    expect(page().textContent).toContain('Aucun avis.');
  });
});
