import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { ContactBlockView } from './contact-block';

describe('F017 contact block', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  async function open(url: string): Promise<void> {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([
          { path: 'contact', component: ContactBlockView },
          { path: 'en/contact', component: ContactBlockView },
        ]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl(url);
    http.expectOne({ method: 'GET', url: '/api/contact' }).flush({ retention_months: 12 });
    await settle();
  }

  async function settle(): Promise<void> {
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }

  afterEach(() => http.verify());

  const page = () => harness.routeNativeElement as HTMLElement;
  const field = (name: string) =>
    page().querySelector<HTMLInputElement | HTMLTextAreaElement>(`[name="${name}"]`)!;
  function type(name: string, value: string): void {
    field(name).value = value;
    field(name).dispatchEvent(new Event('input'));
  }
  function submit() {
    page()
      .querySelector('form')!
      .dispatchEvent(new Event('submit', { cancelable: true }));
    return http.expectOne({ method: 'POST', url: '/api/contact' });
  }

  it('F017-S01 sends the message and thanks the visitor', async () => {
    await open('/contact');
    expect(page().querySelector('[data-testid="privacy"]')!.textContent).toContain('12 mois');
    type('name', 'Léa');
    type('email', 'lea@example.test');
    type('message', 'Un lit bébé ?');
    const request = submit();
    expect(request.request.body).toEqual({
      name: 'Léa',
      email: 'lea@example.test',
      arrival: null,
      departure: null,
      message: 'Un lit bébé ?',
      lang: 'fr',
      website: '',
    });
    request.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    expect(page().querySelector('[data-testid="sent"]')!.textContent).toContain('Merci');
  });

  it('F017-S06 prefills the dates of the quote, and ignores anything else', async () => {
    await open('/contact?arrival=2027-05-03&departure=2027-05-06');
    expect(field('arrival').value).toBe('2027-05-03');
    expect(field('departure').value).toBe('2027-05-06');
    await harness.navigateByUrl('/en/contact?arrival=x&departure=2027-05-06');
    http.expectOne('/api/contact').flush({ retention_months: 12 });
    await settle();
    expect(field('arrival').value).toBe('');
    expect(field('departure').value).toBe('');
  });

  it('F017-S07 shows every mistake in the language of the page', async () => {
    await open('/en/contact');
    const request = submit();
    expect(request.request.body.lang).toBe('en');
    request.flush(
      { error: { code: 'invalid_content', message: 'x', details: ['invalid email address'] } },
      { status: 422, statusText: 'Unprocessable Entity' },
    );
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain('invalid email address');
  });

  it('F017-S04 tells when too many messages were sent, and keeps the text', async () => {
    await open('/contact');
    type('message', 'Encore moi');
    submit().flush(
      { error: { code: 'too_many_attempts', message: 'réessayez plus tard' } },
      { status: 429, statusText: 'Too Many Requests' },
    );
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain('réessayez plus tard');
    expect(field('message').value).toBe('Encore moi');
  });
});
