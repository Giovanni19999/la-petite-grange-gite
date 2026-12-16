import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ApplicationRef } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';

import { ContactMessagesPage } from './contact-messages.page';
import { ContactMessage } from './data-access/contact-messages.api';

const URL = '/api/admin/contact-messages';

const MESSAGE: ContactMessage = {
  id: 7,
  name: 'Léa Martin',
  email: 'lea@example.test',
  arrival: '2027-05-03',
  departure: '2027-05-06',
  message: 'Un lit bébé ?\nMerci',
  lang: 'fr',
  created_at: '2027-03-01T10:00:00Z',
  read: false,
};

describe('F017 messages received page', () => {
  let harness: RouterTestingHarness;
  let http: HttpTestingController;

  beforeEach(async () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([{ path: 'admin/messages-recus', component: ContactMessagesPage }]),
      ],
    });
    harness = await RouterTestingHarness.create();
    http = TestBed.inject(HttpTestingController);
    await harness.navigateByUrl('/admin/messages-recus');
    await list([MESSAGE]);
  });

  afterEach(() => http.verify());

  async function settle(): Promise<void> {
    await TestBed.inject(ApplicationRef).whenStable();
    harness.detectChanges();
  }
  async function list(messages: ContactMessage[]): Promise<void> {
    http.expectOne({ method: 'GET', url: URL }).flush({ retention_months: 12, messages });
    await settle();
  }

  const page = () => harness.routeNativeElement as HTMLElement;
  const button = (text: string, root: ParentNode = page()) =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent?.trim() === text,
    )!;

  it('F017-S08 shows a message with its dates and a reply link, and marks it read', async () => {
    const item = page().querySelector('[data-message="7"]')!;
    expect(item.textContent).toContain('du 03/05/2027 au 06/05/2027');
    expect(item.querySelector('a')!.getAttribute('href')).toMatch(/^mailto:lea%40example\.test\?/);
    expect(page().querySelector('[data-testid="unread"]')!.textContent).toContain('1 non lu');

    button('Marquer lu').click();
    const request = http.expectOne({ method: 'PUT', url: `${URL}/7` });
    expect(request.request.body).toEqual({ read: true });
    request.flush(null);
    await settle();
    await list([{ ...MESSAGE, read: true }]);
    expect(page().querySelector('[data-testid="unread"]')!.textContent).toContain('0 non lu');
  });

  it('F017-S08 deletes a message only once confirmed', async () => {
    button('Supprimer').click();
    await settle();
    const dialog = document.querySelector('[role="alertdialog"]')!;
    expect(dialog.textContent).toContain('Léa Martin');
    button('Supprimer', dialog).click();
    http.expectOne({ method: 'DELETE', url: `${URL}/7` }).flush(null);
    await settle();
    await list([]);
    expect(page().textContent).toContain('Aucun message.');
  });

  it('F017-S09 saves the retention, refuses a wrong one', async () => {
    const field = page().querySelector<HTMLInputElement>('[name="retention"]')!;
    field.value = '40';
    button('Valider').click();
    await settle();
    expect(page().querySelector('[role="alert"]')!.textContent).toContain('entre 1 et 36');
    field.value = '6';
    button('Valider').click();
    const request = http.expectOne({ method: 'PUT', url: `${URL}/settings` });
    expect(request.request.body).toEqual({ retention_months: 6 });
    request.flush(null);
    await settle();
    await list([MESSAGE]);
    expect(page().querySelector('[role="status"]')!.textContent).toContain('Durée enregistrée');
  });
});
