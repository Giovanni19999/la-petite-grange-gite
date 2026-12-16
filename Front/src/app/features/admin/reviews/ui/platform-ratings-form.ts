import { ChangeDetectionStrategy, Component, inject, input, output } from '@angular/core';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import {
  REVIEW_SOURCES,
  ReviewSource,
  parseScore,
  scoreText,
} from '../../../../shared/reviews/scores';
import { PlatformRating, ReviewsAdminApi } from '../data-access/reviews-admin.api';
import { FormState, FormStatus } from './form-status';

/** Overall score of the Airbnb, Booking and Google listings, typed by the owners (F015). */
@Component({
  selector: 'app-platform-ratings-form',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HlmButtonImports, FormStatus],
  template: `
    <form
      #form
      class="flex flex-col gap-3 text-sm"
      aria-label="Notes des plateformes"
      (submit)="$event.preventDefault(); submit(form)"
    >
      <p class="text-muted-foreground">
        Recopiez la note globale et le nombre d'avis de vos annonces. Une note vide n'est pas
        affichée.
      </p>
      @for (platform of platforms; track platform.value) {
        @let rating = of(platform.value);
        <fieldset class="flex flex-wrap items-end gap-3">
          <legend class="font-medium">{{ platform.fr }}</legend>
          <label class="flex flex-col gap-1">
            Note
            <input
              class="h-9 w-16 rounded-md border border-input px-2 text-right"
              inputmode="decimal"
              [name]="platform.value + '-score'"
              [value]="rating ? text(rating.score) : ''"
            />
          </label>
          <select
            aria-label="Barème"
            class="h-9 rounded-md border border-input px-2"
            [name]="platform.value + '-scale'"
          >
            <option value="5" [selected]="(rating?.scale ?? 5) === 5">sur 5</option>
            <option value="10" [selected]="rating?.scale === 10">sur 10</option>
          </select>
          <label class="flex flex-col gap-1">
            Nombre d'avis
            <input
              class="h-9 w-20 rounded-md border border-input px-2 text-right"
              inputmode="numeric"
              [name]="platform.value + '-count'"
              [value]="rating?.count ?? ''"
            />
          </label>
          <label class="flex min-w-52 flex-1 flex-col gap-1">
            Lien de l'annonce (facultatif)
            <input
              class="h-9 rounded-md border border-input px-2"
              type="url"
              maxlength="500"
              placeholder="https://…"
              [name]="platform.value + '-url'"
              [value]="rating?.url ?? ''"
            />
          </label>
        </fieldset>
      }
      <div class="flex flex-wrap items-center gap-3">
        <button hlmBtn size="sm" type="submit" [disabled]="state.busy()">Valider</button>
        <app-form-status [state]="state" savedText="Notes enregistrées." />
      </div>
    </form>
  `,
})
export class PlatformRatingsForm {
  readonly ratings = input.required<readonly PlatformRating[]>();
  readonly changed = output();

  private readonly api = inject(ReviewsAdminApi);
  protected readonly state = new FormState();
  protected readonly platforms = REVIEW_SOURCES.filter((source) => source.value !== 'site');
  protected readonly text = (score: number) => scoreText(score);

  protected of(source: ReviewSource): PlatformRating | undefined {
    return this.ratings().find((rating) => rating.source === source);
  }

  protected async submit(form: HTMLFormElement): Promise<void> {
    const data = new FormData(form);
    const ratings: PlatformRating[] = [];
    const errors: string[] = [];
    for (const { value: source, fr } of this.platforms) {
      const value = (name: string) => String(data.get(`${source}-${name}`) ?? '').trim();
      if (value('score') === '') {
        continue;
      }
      const score = parseScore(value('score'));
      const count = /^\d+$/.test(value('count')) ? Number(value('count')) : null;
      if (score === null || count === null) {
        errors.push(`${fr} : indiquez une note (par exemple 4,6) et un nombre d'avis.`);
        continue;
      }
      ratings.push({ source, score, scale: Number(value('scale')), count, url: value('url') });
    }
    if (errors.length > 0) {
      this.state.refuse(errors);
      return;
    }
    if (await this.state.run(() => firstValueFrom(this.api.saveRatings(ratings)))) {
      this.changed.emit();
    }
  }
}
