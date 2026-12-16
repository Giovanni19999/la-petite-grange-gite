import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { formatShort } from '../../../../shared/dates/dates';
import { outOfTen, scoreText, sourceName } from '../../../../shared/reviews/scores';
import { AdminReview, ReviewStatus, ReviewsAdminApi } from '../data-access/reviews-admin.api';
import { FormState, FormStatus } from './form-status';

export const STATUS_NAMES: Record<ReviewStatus, string> = {
  waiting: 'À modérer',
  approved: 'Validé',
  refused: 'Refusé',
};

/** One review (F015): its content, the decision, whether it is shown, the reply. */
@Component({
  selector: 'app-review-card',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports, FormStatus],
  template: `
    @let r = review();
    <article
      class="flex flex-col gap-2 rounded-lg border p-4 text-sm"
      [class.border-primary]="r.status === 'waiting'"
      [attr.data-review]="r.id"
    >
      <div class="flex flex-wrap items-baseline justify-between gap-2">
        <h3 class="text-base font-semibold">
          {{ r.first_name }} · {{ ten() }}
          @if (r.scale !== 10) {
            <span class="text-sm font-normal text-muted-foreground"
              >({{ original() }}/{{ r.scale }})</span
            >
          }
        </h3>
        <span data-testid="status">{{ statusNames[r.status] }}</span>
      </div>
      <p class="text-muted-foreground">
        {{ source() }} · séjour du {{ short(r.stayed_on) }} · avis du {{ short(r.written_on) }}
        @if (r.lang === 'en') {
          · écrit en anglais
        }
        @if (r.booking_id) {
          ·
          <a class="underline" [routerLink]="['/admin/reservations', r.booking_id]">réservation</a>
        }
      </p>
      @if (r.scores.length > 0) {
        <ul class="flex flex-wrap gap-x-4 gap-y-1">
          @for (score of r.scores; track $index) {
            <li>
              {{ score.label.fr }} {{ score.score }}/10
              @if (!score.counts) {
                <span class="text-muted-foreground">(privé)</span>
              }
            </li>
          }
        </ul>
      }
      @if (r.text) {
        <p class="break-words whitespace-pre-line">{{ r.text }}</p>
      }
      @if (r.private_text) {
        <p class="rounded-md bg-muted p-2 break-words whitespace-pre-line">
          <span class="font-medium">Pour vous uniquement :</span> {{ r.private_text }}
        </p>
      }
      @if (r.refusal_reason) {
        <p class="text-muted-foreground">Raison du refus : {{ r.refusal_reason }}</p>
      }

      <div class="flex flex-wrap items-center gap-2">
        @if (r.status !== 'approved') {
          <button hlmBtn size="sm" type="button" [disabled]="state.busy()" (click)="approve()">
            Approuver
          </button>
        }
        @if (r.status !== 'refused') {
          <button
            hlmBtn
            size="sm"
            variant="outline"
            type="button"
            [disabled]="state.busy()"
            (click)="refusing.set(!refusing())"
          >
            Refuser
          </button>
        }
        @if (r.status === 'approved') {
          @if (r.source === 'site' && !r.consent) {
            <span class="text-muted-foreground" data-testid="no-consent">
              Non publiable : le voyageur n'a pas donné son accord.
            </span>
          } @else {
            <label class="flex items-center gap-2">
              <input
                #shown
                type="checkbox"
                name="shown"
                [checked]="r.shown"
                [disabled]="state.busy()"
                (change)="show(shown.checked)"
              />
              Afficher sur le site
            </label>
          }
        }
        <button
          hlmBtn
          size="sm"
          variant="ghost"
          type="button"
          class="ml-auto"
          [disabled]="state.busy()"
          (click)="removed.emit(r)"
        >
          Supprimer
        </button>
      </div>

      @if (refusing()) {
        <form class="flex flex-col gap-2" (submit)="$event.preventDefault(); refuse(reason.value)">
          <label class="flex flex-col gap-1">
            Raison du refus{{ r.source === 'site' ? ' (envoyée par e-mail au voyageur)' : '' }}
            <textarea
              #reason
              class="min-h-16 rounded-md border border-input p-2"
              name="reason"
              required
              maxlength="500"
            ></textarea>
          </label>
          <div>
            <button hlmBtn size="sm" type="submit" [disabled]="state.busy()">
              Confirmer le refus
            </button>
          </div>
        </form>
      }

      @if (r.status === 'approved') {
        <form class="flex flex-col gap-2" (submit)="$event.preventDefault(); reply(answer.value)">
          <label class="flex flex-col gap-1">
            Votre réponse, publique (vide pour la retirer)
            <textarea
              #answer
              class="min-h-16 rounded-md border border-input p-2"
              name="reply"
              maxlength="4000"
              [value]="r.reply ?? ''"
            ></textarea>
          </label>
          <div class="flex flex-wrap items-center gap-2">
            <button hlmBtn size="sm" variant="outline" type="submit" [disabled]="state.busy()">
              Valider la réponse
            </button>
            @if (r.reply && r.source !== 'site') {
              <button hlmBtn size="sm" variant="ghost" type="button" (click)="copy(r.reply)">
                {{ copied() ? 'Copiée' : 'Copier la réponse' }}
              </button>
              <span class="text-xs text-muted-foreground">
                à coller sur {{ source() }} : elle n'y est pas envoyée.
              </span>
            }
          </div>
        </form>
      }
      <app-form-status [state]="state" />
    </article>
  `,
})
export class ReviewCard {
  readonly review = input.required<AdminReview>();
  /** A change was saved: the list must be read again. */
  readonly changed = output();
  readonly removed = output<AdminReview>();

  private readonly api = inject(ReviewsAdminApi);
  protected readonly state = new FormState();
  protected readonly refusing = signal(false);
  protected readonly copied = signal(false);
  protected readonly statusNames = STATUS_NAMES;
  protected readonly short = formatShort;
  protected readonly ten = computed(() => outOfTen(this.review().out_of_ten));
  protected readonly original = computed(() => scoreText(this.review().score));
  protected readonly source = computed(() => sourceName(this.review().source));

  protected async approve(): Promise<void> {
    await this.act(() =>
      firstValueFrom(this.api.decide(this.review().id, { decision: 'approve' })),
    );
  }

  protected async refuse(reason: string): Promise<void> {
    const decision = { decision: 'refuse', reason } as const;
    if (await this.act(() => firstValueFrom(this.api.decide(this.review().id, decision)))) {
      this.refusing.set(false);
    }
  }

  protected async show(shown: boolean): Promise<void> {
    await this.act(() => firstValueFrom(this.api.show(this.review().id, shown)));
  }

  protected async reply(text: string): Promise<void> {
    this.copied.set(false);
    await this.act(() => firstValueFrom(this.api.reply(this.review().id, text)));
  }

  protected async copy(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.copied.set(true);
    } catch {
      this.state.refuse(['Copie impossible : sélectionnez le texte à la main.']);
    }
  }

  private async act(change: () => Promise<unknown>): Promise<boolean> {
    const done = await this.state.run(change);
    if (done) {
      this.changed.emit();
    }
    return done;
  }
}
