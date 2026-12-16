import { ChangeDetectionStrategy, Component, effect, inject, input, signal } from '@angular/core';
import { Router } from '@angular/router';
import { firstValueFrom } from 'rxjs';

import {
  ReviewSource,
  outOfTen,
  scoreText,
  sourceName,
} from '../../../../../shared/reviews/scores';
import { Lang, ReviewsBlock } from '../../data-access/pages.models';
import { PublishedReviews, ReviewsApi } from '../../data-access/reviews.api';

const TEXT = {
  fr: {
    title: 'Avis des voyageurs',
    count: (count: number) => `${count} avis`,
    on: (score: string, source: string) => `${score} sur ${source}`,
    stay: (month: string) => `Séjour en ${month}`,
    written: (date: string) => `avis du ${date}`,
    reply: 'Réponse des propriétaires',
    rules: 'Règles de modération',
    none: 'Aucun avis pour le moment.',
  },
  en: {
    title: 'Guest reviews',
    count: (count: number) => `${count} ${count > 1 ? 'reviews' : 'review'}`,
    on: (score: string, source: string) => `${score} on ${source}`,
    stay: (month: string) => `Stayed in ${month}`,
    written: (date: string) => `reviewed on ${date}`,
    reply: 'Reply from the owners',
    rules: 'Moderation rules',
    none: 'No reviews yet.',
  },
};

/** "Avis" block (F015): the reviews chosen by the owners, the averages and how they are chosen. */
@Component({
  selector: 'app-reviews-block',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    @let t = text;
    @if (published(); as p) {
      <section class="mx-auto flex max-w-5xl flex-col gap-6 px-4" [attr.aria-label]="t.title">
        @if (block().averages && p.averages.length > 0) {
          <ul class="flex flex-wrap justify-center gap-4" data-testid="averages">
            @for (average of p.averages; track average.source) {
              <li class="rounded-lg border bg-background px-4 py-3 text-center text-foreground">
                <p class="text-2xl font-semibold">{{ ten(average.out_of_ten) }}</p>
                <p class="text-sm">
                  @if (average.url) {
                    <a
                      class="underline"
                      target="_blank"
                      rel="noopener noreferrer"
                      [href]="average.url"
                      >{{ name(average.source) }}</a
                    >
                  } @else {
                    {{ name(average.source) }}
                  }
                  · {{ t.count(average.count) }}
                </p>
                @if (average.scale !== 10) {
                  <p class="text-xs text-muted-foreground">
                    {{ onScale(average.score, average.scale) }}
                  </p>
                }
              </li>
            }
          </ul>
        }

        @if (p.reviews.length > 0) {
          <ul
            [class]="
              block().layout === 'carousel'
                ? 'flex snap-x snap-mandatory gap-4 overflow-x-auto pb-3'
                : 'grid gap-4 @3xl:grid-cols-2'
            "
            [attr.tabindex]="block().layout === 'carousel' ? 0 : null"
            [attr.aria-label]="t.title"
            data-testid="reviews"
          >
            @for (review of p.reviews; track $index) {
              <li
                class="flex flex-col gap-2 rounded-lg border bg-background p-4 text-sm text-foreground"
                [class]="
                  block().layout === 'carousel' ? 'w-[85%] shrink-0 snap-center @3xl:w-96' : ''
                "
              >
                <div class="flex items-baseline justify-between gap-2">
                  <p class="text-base font-semibold">{{ review.first_name }}</p>
                  <p class="text-lg font-semibold">{{ ten(review.out_of_ten) }}</p>
                </div>
                <p class="text-xs text-muted-foreground">
                  {{ t.stay(month(review.stay_month)) }}, {{ t.written(day(review.written_on)) }} ·
                  {{
                    review.scale === 10
                      ? name(review.source)
                      : t.on(onScale(review.score, review.scale), name(review.source))
                  }}
                </p>
                @if (review.text) {
                  <p class="break-words whitespace-pre-line" [attr.lang]="review.lang">
                    {{ review.text }}
                  </p>
                }
                @if (review.scores.length > 0) {
                  <ul class="flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">
                    @for (score of review.scores; track $index) {
                      <li>{{ score.label }} {{ score.score }}/10</li>
                    }
                  </ul>
                }
                @if (review.reply) {
                  <div class="mt-1 border-l-2 pl-3">
                    <p class="font-medium">{{ t.reply }}</p>
                    <p class="break-words whitespace-pre-line">{{ review.reply }}</p>
                  </div>
                }
              </li>
            }
          </ul>
        } @else {
          <p class="text-center text-sm">{{ t.none }}</p>
        }

        <div class="text-xs opacity-80" data-testid="transparency">
          <p class="whitespace-pre-line">{{ p.transparency }}</p>
          <details class="mt-1">
            <summary class="cursor-pointer underline">{{ t.rules }}</summary>
            <p class="mt-1 whitespace-pre-line">{{ p.rules }}</p>
          </details>
        </div>
      </section>
    }
  `,
})
export class ReviewsBlockView {
  readonly block = input.required<ReviewsBlock>();

  private readonly api = inject(ReviewsApi);
  private readonly lang: Lang = inject(Router).url.startsWith('/en') ? 'en' : 'fr';
  protected readonly text = TEXT[this.lang];
  protected readonly published = signal<PublishedReviews | null>(null);

  constructor() {
    effect(() => {
      const { sources, count } = this.block();
      void this.load(sources, count);
    });
  }

  protected name(source: ReviewSource): string {
    return sourceName(source, this.lang);
  }

  protected ten(tenths: number): string {
    return outOfTen(tenths, this.lang);
  }

  protected onScale(score: number, scale: number): string {
    return `${scoreText(score, this.lang)}/${scale}`;
  }

  /** `2027-05` → "mai 2027". */
  protected month(value: string): string {
    return this.format(`${value}-01`, { month: 'long', year: 'numeric' });
  }

  protected day(value: string): string {
    return this.format(value, { day: 'numeric', month: 'long', year: 'numeric' });
  }

  private format(value: string, options: Intl.DateTimeFormatOptions): string {
    const locale = this.lang === 'fr' ? 'fr-FR' : 'en-GB';
    return new Intl.DateTimeFormat(locale, { ...options, timeZone: 'UTC' }).format(new Date(value));
  }

  private async load(sources: readonly ReviewSource[], count: number): Promise<void> {
    try {
      this.published.set(await firstValueFrom(this.api.published(this.lang, sources, count)));
    } catch {
      this.published.set(null);
    }
  }
}
