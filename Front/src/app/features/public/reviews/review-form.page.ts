import { HttpErrorResponse } from '@angular/common/http';
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  signal,
  untracked,
} from '@angular/core';
import { Meta, Title } from '@angular/platform-browser';
import { firstValueFrom } from 'rxjs';

import { longDate } from '../booking/booking-texts';
import { CurrentPage } from '../pages/data-access/current-page';
import { Lang } from '../pages/data-access/pages.models';
import { ReviewForm, ReviewsApi } from '../pages/data-access/reviews.api';

const TEXT = {
  fr: {
    title: 'Votre avis',
    hello: (name: string) => `Bonjour ${name}, comment s’est passé votre séjour ?`,
    stay: (from: string, to: string) => `Séjour du ${from} au ${to}`,
    scores: 'Vos notes sur 10',
    optional: 'Chaque note est facultative, une au moins est nécessaire.',
    private: 'vu par les propriétaires uniquement',
    noOpinion: 'Sans avis',
    comment: 'Votre commentaire (facultatif)',
    commentHelp: 'Il peut être publié sur le site avec votre prénom et le mois du séjour.',
    privateText: 'Un mot aux propriétaires (facultatif)',
    privateHelp: 'Il n’est jamais publié.',
    consent: 'J’accepte que mon avis soit publié sur ce site avec mon prénom.',
    rules: 'Règles de modération',
    send: 'Envoyer mon avis',
    sending: 'Envoi en cours…',
    sent: 'Merci ! Votre avis est envoyé aux propriétaires.',
    refused: 'Votre avis n’a pas pu être envoyé :',
    notFound: 'Ce lien ne correspond à aucun séjour.',
    error: 'Une erreur est survenue, réessayez plus tard.',
  },
  en: {
    title: 'Your review',
    hello: (name: string) => `Hello ${name}, how was your stay?`,
    stay: (from: string, to: string) => `Stay from ${from} to ${to}`,
    scores: 'Your scores out of 10',
    optional: 'Each score is optional, at least one is needed.',
    private: 'seen by the owners only',
    noOpinion: 'No opinion',
    comment: 'Your comment (optional)',
    commentHelp: 'It may be published on the site with your first name and the month of the stay.',
    privateText: 'A word to the owners (optional)',
    privateHelp: 'It is never published.',
    consent: 'I agree to my review being published on this site with my first name.',
    rules: 'Moderation rules',
    send: 'Send my review',
    sending: 'Sending…',
    sent: 'Thank you! Your review has been sent to the owners.',
    refused: 'Your review could not be sent:',
    notFound: 'This link does not match any stay.',
    error: 'Something went wrong, please try again later.',
  },
};

const SCORES = Array.from({ length: 10 }, (_, index) => index + 1);

/** The review of a stay (F015), reached by the link sent to the guest after the departure. */
@Component({
  selector: 'app-review-form-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    @let t = text();
    <section class="mx-auto flex max-w-3xl flex-col gap-6 px-4 py-10">
      <h1 class="text-3xl font-semibold tracking-tight">{{ t.title }}</h1>
      @if (sent()) {
        <p class="rounded-md bg-primary/10 p-3" role="status" data-testid="sent">{{ t.sent }}</p>
      } @else if (form(); as f) {
        <div>
          <p>{{ t.hello(f.first_name) }}</p>
          <p class="text-sm text-muted-foreground">
            {{ t.stay(long(f.arrival), long(f.departure)) }}
          </p>
        </div>
        @if (f.closed) {
          <p class="rounded-md border p-3" role="status" data-testid="closed">{{ f.closed }}</p>
        } @else {
          <form
            class="flex flex-col gap-6 text-sm"
            (submit)="$event.preventDefault(); submit(f, comment.value, word.value, agree.checked)"
          >
            <div class="flex flex-col gap-4">
              <h2 class="text-lg font-semibold">{{ t.scores }}</h2>
              <p class="text-muted-foreground">{{ t.optional }}</p>
              @for (criterion of f.criteria; track criterion.id) {
                <fieldset>
                  <legend class="mb-1 font-medium">
                    {{ criterion.label }}
                    @if (criterion.private) {
                      <span class="font-normal text-muted-foreground">({{ t.private }})</span>
                    }
                  </legend>
                  <div class="flex flex-wrap gap-1">
                    @for (score of choices; track score) {
                      <label
                        class="flex h-10 min-w-10 cursor-pointer items-center justify-center rounded-md border border-input px-2 has-checked:bg-primary has-checked:text-primary-foreground has-focus-visible:ring-2 has-focus-visible:ring-ring"
                      >
                        <input
                          class="sr-only"
                          type="radio"
                          [name]="'criterion-' + criterion.id"
                          [value]="score"
                          [checked]="scores()[criterion.id] === score"
                          (change)="rate(criterion.id, score)"
                        />
                        {{ score }}
                      </label>
                    }
                    <label
                      class="flex h-10 cursor-pointer items-center rounded-md border border-input px-2 has-checked:bg-muted has-focus-visible:ring-2 has-focus-visible:ring-ring"
                    >
                      <input
                        class="sr-only"
                        type="radio"
                        value=""
                        [name]="'criterion-' + criterion.id"
                        [checked]="scores()[criterion.id] === undefined"
                        (change)="rate(criterion.id, null)"
                      />
                      {{ t.noOpinion }}
                    </label>
                  </div>
                </fieldset>
              }
            </div>
            <label class="flex flex-col gap-1">
              <span class="font-medium">{{ t.comment }}</span>
              <textarea
                #comment
                class="min-h-32 rounded-md border border-input bg-background p-2"
                name="text"
                maxlength="4000"
              ></textarea>
              <span class="text-xs text-muted-foreground">{{ t.commentHelp }}</span>
            </label>
            <label class="flex flex-col gap-1">
              <span class="font-medium">{{ t.privateText }}</span>
              <textarea
                #word
                class="min-h-20 rounded-md border border-input bg-background p-2"
                name="private_text"
                maxlength="4000"
              ></textarea>
              <span class="text-xs text-muted-foreground">{{ t.privateHelp }}</span>
            </label>
            <label class="flex items-start gap-2">
              <input #agree class="mt-0.5 size-4" type="checkbox" name="consent" />
              {{ t.consent }}
            </label>
            <details class="text-xs text-muted-foreground">
              <summary class="cursor-pointer underline">{{ t.rules }}</summary>
              <p class="mt-1 whitespace-pre-line">{{ f.rules }}</p>
              <p class="mt-1 whitespace-pre-line">{{ f.transparency }}</p>
            </details>
            @if (errors().length > 0) {
              <div role="alert" class="text-destructive">
                <p>{{ t.refused }}</p>
                <ul class="list-inside list-disc">
                  @for (error of errors(); track error) {
                    <li>{{ error }}</li>
                  }
                </ul>
              </div>
            }
            <div>
              <button
                type="submit"
                class="inline-flex h-11 items-center rounded-md bg-primary px-6 font-medium text-primary-foreground hover:opacity-90 disabled:opacity-60"
                [disabled]="busy()"
              >
                {{ busy() ? t.sending : t.send }}
              </button>
            </div>
          </form>
        }
      } @else if (notFound()) {
        <p role="alert">{{ t.notFound }}</p>
      } @else if (loadError()) {
        <p role="alert">{{ t.error }}</p>
      }
    </section>
  `,
})
export class ReviewFormPage {
  readonly lang = input<Lang>('fr');
  readonly token = input.required<string>();

  private readonly api = inject(ReviewsApi);
  private readonly current = inject(CurrentPage);
  private readonly title = inject(Title);
  private readonly meta = inject(Meta);

  protected readonly choices = SCORES;
  protected readonly text = computed(() => TEXT[this.lang()]);
  protected readonly form = signal<ReviewForm | null>(null);
  protected readonly scores = signal<Record<number, number | undefined>>({});
  protected readonly notFound = signal(false);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly sent = signal(false);
  protected readonly errors = signal<string[]>([]);

  constructor() {
    effect(() => {
      const [token, lang] = [this.token(), this.lang()];
      this.current.alternates.set({ fr: `/avis/${token}`, en: `/en/review/${token}` });
      this.meta.updateTag({ name: 'robots', content: 'noindex' });
      this.title.setTitle(`${TEXT[lang].title} - La Petite Grange`);
      void untracked(() => this.load(token, lang));
    });
  }

  protected long(date: string): string {
    return longDate(date, this.lang());
  }

  protected rate(criterion: number, score: number | null): void {
    this.scores.update((scores) => ({ ...scores, [criterion]: score ?? undefined }));
  }

  protected async submit(
    form: ReviewForm,
    text: string,
    privateText: string,
    consent: boolean,
  ): Promise<void> {
    if (this.busy()) {
      return;
    }
    this.busy.set(true);
    this.errors.set([]);
    const scores: Record<number, number> = {};
    for (const { id } of form.criteria) {
      const score = this.scores()[id];
      if (score !== undefined) {
        scores[id] = score;
      }
    }
    try {
      await firstValueFrom(
        this.api.write(this.token(), {
          scores,
          text,
          private_text: privateText,
          consent,
          lang: this.lang(),
        }),
      );
      this.sent.set(true);
    } catch (error) {
      const refused = error instanceof HttpErrorResponse && error.status < 500 ? error : null;
      const body = refused?.error as {
        error?: { message?: string; details?: string[] };
      } | null;
      const details = body?.error?.details ?? [];
      this.errors.set(details.length > 0 ? details : [body?.error?.message ?? this.text().error]);
    } finally {
      this.busy.set(false);
    }
  }

  private async load(token: string, lang: Lang): Promise<void> {
    this.notFound.set(false);
    this.loadError.set(false);
    try {
      this.form.set(await firstValueFrom(this.api.form(token, lang)));
    } catch (error) {
      this.form.set(null);
      if (error instanceof HttpErrorResponse && error.status === 404) {
        this.notFound.set(true);
      } else {
        this.loadError.set(true);
      }
    }
  }
}
