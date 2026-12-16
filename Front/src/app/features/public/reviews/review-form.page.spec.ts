import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { ReviewForm } from '../pages/data-access/reviews.api';
import { ReviewFormPage } from './review-form.page';

const FORM: ReviewForm = {
  first_name: 'Léa',
  arrival: '2027-05-03',
  departure: '2027-05-06',
  closed: null,
  criteria: [
    { id: 1, label: 'Propreté', private: false },
    { id: 6, label: 'Literie', private: true },
  ],
  transparency: 'Avis choisis par les propriétaires.',
  rules: 'Chaque avis est lu.',
};

describe('F015 review form', () => {
  let fixture: ComponentFixture<ReviewFormPage>;
  let http: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    fixture = TestBed.createComponent(ReviewFormPage);
    fixture.componentRef.setInput('token', 'abc');
    http = TestBed.inject(HttpTestingController);
    fixture.detectChanges();
  });

  afterEach(() => http.verify());

  const page = () => fixture.nativeElement as HTMLElement;
  const field = <T extends HTMLElement>(selector: string) => page().querySelector<T>(selector)!;

  async function settle(): Promise<void> {
    await fixture.whenStable();
    fixture.detectChanges();
  }
  async function load(form: ReviewForm): Promise<void> {
    http.expectOne('/api/reviews/form/abc?lang=fr').flush(form);
    await settle();
  }

  it('F015-S01 sends the scores given, the texts and the consent', async () => {
    await load(FORM);
    expect(page().textContent).toContain('Bonjour Léa');
    expect(page().textContent).toContain('vu par les propriétaires uniquement');
    field<HTMLInputElement>('[name="criterion-1"][value="9"]').click();
    field<HTMLInputElement>('[name="criterion-6"][value="6"]').click();
    field<HTMLInputElement>('[name="criterion-6"][value=""]').click();
    field<HTMLTextAreaElement>('[name="text"]').value = 'Très bon séjour';
    field<HTMLInputElement>('[name="consent"]').click();
    field<HTMLButtonElement>('button[type="submit"]').click();
    const request = http.expectOne({ method: 'POST', url: '/api/reviews/form/abc' });
    expect(request.request.body).toEqual({
      scores: { 1: 9 },
      text: 'Très bon séjour',
      private_text: '',
      consent: true,
      lang: 'fr',
    });
    request.flush(null, { status: 201, statusText: 'Created' });
    await settle();
    expect(field('[data-testid="sent"]').textContent).toContain('Merci');
  });

  it('F015-S01 tells what is wrong and keeps the form', async () => {
    await load(FORM);
    field<HTMLButtonElement>('button[type="submit"]').click();
    http
      .expectOne({ method: 'POST', url: '/api/reviews/form/abc' })
      .flush(
        { error: { message: 'Invalide', details: ['donnez une note'] } },
        { status: 422, statusText: 'Invalid' },
      );
    await settle();
    expect(field('[role="alert"]').textContent).toContain('donnez une note');
    expect(field('form')).not.toBeNull();
  });

  it('F015-S08 explains why the review cannot be written', async () => {
    await load({ ...FORM, closed: 'Cette réservation est annulée.' });
    expect(field('[data-testid="closed"]').textContent).toContain('annulée');
    expect(page().querySelector('form')).toBeNull();
  });

  it('F015-S08 says that the link is unknown', async () => {
    http
      .expectOne('/api/reviews/form/abc?lang=fr')
      .flush(null, { status: 404, statusText: 'Not Found' });
    await settle();
    expect(field('[role="alert"]').textContent).toContain('aucun séjour');
  });
});
