import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  linkedSignal,
  output,
} from '@angular/core';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ReviewCriterion, ReviewsAdminApi } from '../data-access/reviews-admin.api';
import { FormState, FormStatus } from './form-status';

/** Criteria of the review form (F015): labels, order, active, counted or private. */
@Component({
  selector: 'app-review-criteria-form',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HlmButtonImports, FormStatus],
  template: `
    <form
      class="flex flex-col gap-3 text-sm"
      aria-label="Critères"
      (submit)="$event.preventDefault(); submit()"
    >
      <p class="text-muted-foreground">
        Un critère « compté » entre dans la note globale et s'affiche sur le site. Les autres
        restent privés : vous seuls voyez leur note. Les avis déjà reçus ne changent pas.
      </p>
      <ul class="flex flex-col gap-2">
        @for (criterion of draft(); track $index; let first = $first, last = $last) {
          <li class="flex flex-wrap items-center gap-2 rounded-md border p-2" data-criterion>
            <input
              #fr
              class="h-9 rounded-md border border-input px-2"
              aria-label="Libellé en français"
              required
              maxlength="80"
              [value]="criterion.label.fr"
              (input)="patch($index, { label: { fr: fr.value, en: criterion.label.en } })"
            />
            <input
              #en
              class="h-9 rounded-md border border-input px-2"
              aria-label="Libellé en anglais"
              placeholder="English"
              required
              maxlength="80"
              [value]="criterion.label.en"
              (input)="patch($index, { label: { fr: criterion.label.fr, en: en.value } })"
            />
            <label class="flex items-center gap-1">
              <input
                #active
                type="checkbox"
                [checked]="criterion.active"
                (change)="patch($index, { active: active.checked })"
              />
              Actif
            </label>
            <label class="flex items-center gap-1">
              <input
                #counts
                type="checkbox"
                [checked]="criterion.counts"
                (change)="patch($index, { counts: counts.checked })"
              />
              Compté
            </label>
            <span class="ml-auto flex gap-1">
              <button
                hlmBtn
                size="sm"
                variant="ghost"
                type="button"
                aria-label="Monter"
                [disabled]="first"
                (click)="move($index, -1)"
              >
                ↑
              </button>
              <button
                hlmBtn
                size="sm"
                variant="ghost"
                type="button"
                aria-label="Descendre"
                [disabled]="last"
                (click)="move($index, 1)"
              >
                ↓
              </button>
              <button hlmBtn size="sm" variant="ghost" type="button" (click)="remove($index)">
                Retirer
              </button>
            </span>
          </li>
        }
      </ul>
      <div class="flex flex-wrap items-center gap-3">
        <button hlmBtn size="sm" variant="outline" type="button" (click)="add()">
          Ajouter un critère
        </button>
        <button hlmBtn size="sm" type="submit" [disabled]="state.busy()">Valider</button>
        <app-form-status [state]="state" savedText="Critères enregistrés." />
      </div>
    </form>
  `,
})
export class ReviewCriteriaForm {
  readonly criteria = input.required<readonly ReviewCriterion[]>();
  readonly changed = output();

  private readonly api = inject(ReviewsAdminApi);
  protected readonly state = new FormState();
  /** As text: a reload that brings the same criteria keeps what is being typed. */
  private readonly stored = computed(() => JSON.stringify(this.criteria()));
  protected readonly draft = linkedSignal<ReviewCriterion[]>(
    () => JSON.parse(this.stored()) as ReviewCriterion[],
  );

  protected patch(index: number, change: Partial<ReviewCriterion>): void {
    this.draft.update((criteria) =>
      criteria.map((criterion, at) => (at === index ? { ...criterion, ...change } : criterion)),
    );
  }

  protected move(index: number, by: -1 | 1): void {
    this.draft.update((criteria) => {
      const moved = [...criteria];
      const [criterion] = moved.splice(index, 1);
      moved.splice(index + by, 0, criterion);
      return moved;
    });
  }

  protected remove(index: number): void {
    this.draft.update((criteria) => criteria.filter((_, at) => at !== index));
  }

  protected add(): void {
    this.draft.update((criteria) => [
      ...criteria,
      { id: null, label: { fr: '', en: '' }, active: true, counts: true },
    ]);
  }

  protected async submit(): Promise<void> {
    if (await this.state.run(() => firstValueFrom(this.api.saveCriteria(this.draft())))) {
      this.changed.emit();
    }
  }
}
