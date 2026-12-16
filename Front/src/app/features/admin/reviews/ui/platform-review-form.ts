import { ChangeDetectionStrategy, Component, inject, output } from '@angular/core';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { todayInParis } from '../../../../shared/dates/dates';
import { REVIEW_SOURCES, ReviewSource, parseScore } from '../../../../shared/reviews/scores';
import { ReviewsAdminApi } from '../data-access/reviews-admin.api';
import { FormState, FormStatus } from './form-status';

/** A review copied from Airbnb, Booking or Google by the owners (F015). */
@Component({
  selector: 'app-platform-review-form',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HlmButtonImports, FormStatus],
  template: `
    <form
      #form
      class="flex flex-col gap-3 text-sm"
      aria-label="Ajouter un avis"
      (submit)="$event.preventDefault(); submit(form)"
    >
      <div class="flex flex-wrap gap-3">
        <label class="flex flex-col gap-1">
          Source
          <select name="source" class="h-9 rounded-md border border-input px-2">
            @for (source of platforms; track source.value) {
              <option [value]="source.value">{{ source.fr }}</option>
            }
          </select>
        </label>
        <label class="flex flex-col gap-1">
          Prénom
          <input
            class="h-9 rounded-md border border-input px-2"
            name="first_name"
            required
            maxlength="100"
          />
        </label>
        <label class="flex flex-col gap-1">
          Note
          <span class="flex items-center gap-1">
            <input
              class="h-9 w-16 rounded-md border border-input px-2 text-right"
              name="score"
              inputmode="decimal"
              required
              placeholder="4,6"
            />
            <select
              name="scale"
              aria-label="Barème"
              class="h-9 rounded-md border border-input px-2"
            >
              <option value="5">sur 5</option>
              <option value="10">sur 10</option>
            </select>
          </span>
        </label>
        <label class="flex flex-col gap-1">
          Date du séjour
          <input
            class="h-9 rounded-md border border-input px-2"
            type="date"
            name="stayed_on"
            required
            [max]="today"
          />
        </label>
        <label class="flex flex-col gap-1">
          Date de l'avis
          <input
            class="h-9 rounded-md border border-input px-2"
            type="date"
            name="written_on"
            required
            [max]="today"
          />
        </label>
        <label class="flex flex-col gap-1">
          Langue
          <select name="lang" class="h-9 rounded-md border border-input px-2">
            <option value="fr">Français</option>
            <option value="en">Anglais</option>
          </select>
        </label>
      </div>
      <label class="flex flex-col gap-1">
        Texte de l'avis (facultatif)
        <textarea
          class="min-h-20 rounded-md border border-input p-2"
          name="text"
          maxlength="4000"
        ></textarea>
      </label>
      <div class="flex flex-wrap items-center gap-3">
        <button hlmBtn size="sm" type="submit" [disabled]="state.busy()">Valider</button>
        <app-form-status [state]="state" savedText="Avis ajouté, à modérer." />
      </div>
    </form>
  `,
})
export class PlatformReviewForm {
  readonly changed = output();

  private readonly api = inject(ReviewsAdminApi);
  protected readonly state = new FormState();
  protected readonly today = todayInParis();
  protected readonly platforms = REVIEW_SOURCES.filter((source) => source.value !== 'site');

  protected async submit(form: HTMLFormElement): Promise<void> {
    const data = new FormData(form);
    const value = (name: string) => String(data.get(name) ?? '');
    const score = parseScore(value('score'));
    if (score === null) {
      this.state.refuse(['Note : un nombre, par exemple 4,6.']);
      return;
    }
    const added = await this.state.run(() =>
      firstValueFrom(
        this.api.add({
          source: value('source') as ReviewSource,
          first_name: value('first_name'),
          stayed_on: value('stayed_on'),
          written_on: value('written_on'),
          score,
          scale: Number(value('scale')),
          text: value('text'),
          lang: value('lang') === 'en' ? 'en' : 'fr',
        }),
      ),
    );
    if (added) {
      form.reset();
      this.changed.emit();
    }
  }
}
