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
});
