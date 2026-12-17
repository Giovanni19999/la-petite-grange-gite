import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { DashboardPage } from './dashboard.page';

describe('admin home', () => {
  it('F017-S08 shows how many contact messages are unread', async () => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    const fixture = TestBed.createComponent(DashboardPage);
    const http = TestBed.inject(HttpTestingController);
    http.expectOne('/api/admin/contact-messages/unread').flush({ count: 2 });
    http.match(() => true).forEach((request) => request.flush({ count: 0 }));
    await fixture.whenStable();
    fixture.detectChanges();
    const badge = fixture.nativeElement.querySelector('[data-testid="unread"]') as HTMLElement;
    expect(badge.textContent).toContain('2 non lus');
  });

  it('F015-S10 shows how many reviews wait for the moderation', async () => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    const fixture = TestBed.createComponent(DashboardPage);
    const http = TestBed.inject(HttpTestingController);
    http.expectOne('/api/admin/reviews/waiting').flush({ count: 1 });
    http.match(() => true).forEach((request) => request.flush({ count: 0 }));
    await fixture.whenStable();
    fixture.detectChanges();
    const page = fixture.nativeElement as HTMLElement;
    expect(page.querySelector('[data-testid="waiting-reviews"]')!.textContent).toContain(
      '1 à modérer',
    );
  });

  it('F013-S04 warns when the channel manager does not answer', async () => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    const fixture = TestBed.createComponent(DashboardPage);
    const http = TestBed.inject(HttpTestingController);
    http.expectOne('/api/admin/channel-manager/outage').flush({ outage: true });
    http.match(() => true).forEach((request) => request.flush({ count: 0 }));
    await fixture.whenStable();
    fixture.detectChanges();
    const page = fixture.nativeElement as HTMLElement;
    expect(page.querySelector('[data-testid="platform-outage"]')!.textContent).toContain(
      'interrompus',
    );
  });

  it('F011-S06 warns when the classification is to be renewed', async () => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    const fixture = TestBed.createComponent(DashboardPage);
    const http = TestBed.inject(HttpTestingController);
    http.expectOne('/api/admin/tourist-tax').flush({ renewal_due: true });
    http.match(() => true).forEach((request) => request.flush({ count: 0 }));
    await fixture.whenStable();
    fixture.detectChanges();
    const page = fixture.nativeElement as HTMLElement;
    expect(page.querySelector('[data-testid="renewal"]')!.textContent).toContain('à renouveler');
  });
});
