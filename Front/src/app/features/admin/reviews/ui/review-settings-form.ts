import { ChangeDetectionStrategy, Component, inject, input, output } from '@angular/core';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { parseScore, scoreText } from '../../../../shared/reviews/scores';
import { ReviewSettings, ReviewsAdminApi } from '../data-access/reviews-admin.api';
import { FormState, FormStatus } from './form-status';

/** Alert, reminder, texts of the platforms and public mentions (F015). */
@Component({
  selector: 'app-review-settings-form',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HlmButtonImports, FormStatus],
  template: `
    @let s = settings();
    <form
      #form
      class="flex flex-col gap-4 text-sm"
      aria-label="Réglages des avis"
      (submit)="$event.preventDefault(); submit(form)"
    >
      <div class="flex flex-wrap gap-4">
        <label class="flex flex-col gap-1">
          M'alerter sous la note de (sur 10)
          <input
            class="h-9 w-20 rounded-md border border-input px-2 text-right"
            name="alert"
            inputmode="decimal"
            [value]="text(s.alert_under * 10)"
          />
        </label>
        <label class="flex flex-col gap-1">
          Me rappeler un avis à modérer après (jours)
          <input
            class="h-9 w-20 rounded-md border border-input px-2 text-right"
            name="reminder"
            inputmode="numeric"
            [value]="s.reminder_days"
          />
        </label>
      </div>
      <div>
        <label class="flex items-center gap-2">
          <input type="checkbox" name="platform_texts" [checked]="s.platform_texts" />
          Afficher le texte des avis Airbnb, Booking et Google sur le site
        </label>
        <p class="mt-1 text-xs text-muted-foreground">
          À activer seulement après avoir vérifié que les conditions de chaque plateforme le
          permettent. Sans cela, seuls la note, le prénom et la date sont affichés.
        </p>
      </div>
      <div class="grid gap-3 md:grid-cols-2">
        @for (field of fields; track field.name) {
          <label class="flex flex-col gap-1">
            {{ field.label }}
            <textarea
              class="min-h-28 rounded-md border border-input p-2"
              required
              maxlength="4000"
              [name]="field.name"
              [value]="field.of(s)"
            ></textarea>
          </label>
        }
      </div>
      <div class="flex flex-wrap items-center gap-3">
        <button hlmBtn size="sm" type="submit" [disabled]="state.busy()">Valider</button>
        <app-form-status [state]="state" savedText="Réglages enregistrés." />
      </div>
    </form>
  `,
})
export class ReviewSettingsForm {
  readonly settings = input.required<ReviewSettings>();
  readonly changed = output();

  private readonly api = inject(ReviewsAdminApi);
  protected readonly state = new FormState();
  protected readonly text = (score: number) => scoreText(score);
  protected readonly fields: readonly {
    name: string;
    label: string;
    of: (settings: ReviewSettings) => string;
  }[] = [
    {
      name: 'transparency_fr',
      label: 'Mention de transparence (français)',
      of: (settings) => settings.transparency.fr,
    },
    {
      name: 'transparency_en',
      label: 'Mention de transparence (anglais)',
      of: (settings) => settings.transparency.en,
    },
    { name: 'rules_fr', label: 'Règles de modération (français)', of: ({ rules }) => rules.fr },
    { name: 'rules_en', label: 'Règles de modération (anglais)', of: ({ rules }) => rules.en },
  ];

  protected async submit(form: HTMLFormElement): Promise<void> {
    const data = new FormData(form);
    const value = (name: string) => String(data.get(name) ?? '').trim();
    const alert = parseScore(value('alert'));
    const reminder = /^\d{1,2}$/.test(value('reminder')) ? Number(value('reminder')) : null;
    if (alert === null || alert > 1000 || alert % 10 !== 0 || reminder === null) {
      this.state.refuse(['Indiquez une note de 0 à 10 (par exemple 7,5) et un nombre de jours.']);
      return;
    }
    const saved = await this.state.run(() =>
      firstValueFrom(
        this.api.saveSettings({
          alert_under: alert / 10,
          reminder_days: reminder,
          platform_texts: data.has('platform_texts'),
          transparency: { fr: value('transparency_fr'), en: value('transparency_en') },
          rules: { fr: value('rules_fr'), en: value('rules_en') },
        }),
      ),
    );
    if (saved) {
      this.changed.emit();
    }
  }
}
