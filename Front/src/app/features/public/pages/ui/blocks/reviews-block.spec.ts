import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';

import { ReviewsBlock } from '../../data-access/pages.models';
import { PublishedReviews } from '../../data-access/reviews.api';
import { ReviewsBlockView } from './reviews-block';

const BLOCK: ReviewsBlock = {
  id: 'reviews-1',
  type: 'reviews',
  background: 'background',
  spacing: 'medium',
  hide_on_mobile: false,
  count: 6,
  sources: ['site', 'airbnb'],
  averages: true,
  layout: 'list',
};

const PUBLISHED: PublishedReviews = {
  reviews: [
    {
      source: 'site',
      first_name: 'Léa',
      stay_month: '2027-05',
      written_on: '2027-05-08',
      score: 850,
      scale: 10,
      out_of_ten: 85,
      text: 'Très bon séjour',
      lang: 'fr',
      scores: [{ label: 'Propreté', score: 9 }],
      reply: 'Merci Léa !',
    },
    {
      source: 'airbnb',
      first_name: 'Tom',
      stay_month: '2027-04',
      written_on: '2027-04-20',
      score: 460,
      scale: 5,
      out_of_ten: 92,
      text: null,
      lang: 'en',
      scores: [],
      reply: null,
    },
  ],
  averages: [
    { source: 'site', score: 850, scale: 10, out_of_ten: 85, count: 2, url: null },
    {
      source: 'airbnb',
      score: 480,
      scale: 5,
      out_of_ten: 96,
      count: 25,
      url: 'https://example.test/rooms/1',
    },
  ],
  transparency: 'Avis choisis par les propriétaires.',
  rules: 'Chaque avis est lu.',
};

describe('F015 reviews block', () => {
  let fixture: ComponentFixture<ReviewsBlockView>;
  let http: HttpTestingController;

  async function show(block: ReviewsBlock, published: PublishedReviews): Promise<HTMLElement> {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting(), provideRouter([])],
    });
    fixture = TestBed.createComponent(ReviewsBlockView);
    fixture.componentRef.setInput('block', block);
    http = TestBed.inject(HttpTestingController);
    fixture.detectChanges();
    http.expectOne('/api/reviews?lang=fr&sources=site,airbnb&count=6').flush(published);
    await fixture.whenStable();
    fixture.detectChanges();
    return fixture.nativeElement as HTMLElement;
  }

  it('F015-S03 F015-S06 shows the reviews out of 10, the original score and the reply', async () => {
    const page = await show(BLOCK, PUBLISHED);
    const [lea, tom] = Array.from(page.querySelectorAll('[data-testid="reviews"] > li'));
    expect(lea.textContent).toContain('8,5/10');
    expect(lea.textContent).toContain('Séjour en mai 2027');
    expect(lea.textContent).toContain('Propreté 9/10');
    expect(lea.textContent).toContain('Merci Léa !');
    expect(tom.textContent).toContain('9,2/10');
    expect(tom.textContent).toContain('4,6/5 sur Airbnb');
    expect(page.textContent).toContain('Avis choisis par les propriétaires.');
  });

  it('F015-S11 shows the average of each source, unless switched off', async () => {
    const page = await show(BLOCK, PUBLISHED);
    const averages = page.querySelector('[data-testid="averages"]')!;
    expect(averages.textContent).toContain('9,6/10');
    expect(averages.textContent).toContain('25 avis');
    expect(averages.querySelector('a')!.getAttribute('href')).toBe('https://example.test/rooms/1');
    fixture.componentRef.setInput('block', { ...BLOCK, averages: false });
    fixture.detectChanges();
    http.match(() => true);
    expect(page.querySelector('[data-testid="averages"]')).toBeNull();
  });

  it('F015-S04 says when there is no review to show', async () => {
    const page = await show(BLOCK, { ...PUBLISHED, reviews: [], averages: [] });
    expect(page.textContent).toContain('Aucun avis pour le moment.');
  });
});
