import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { firstValueFrom } from 'rxjs';

import { ConfirmDialog } from '../../../shared/confirm/confirm-dialog';
import { REVIEW_SOURCES } from '../../../shared/reviews/scores';
import {
  AdminReview,
  ReviewDesk,
  ReviewsAdminApi,
  refusals,
} from './data-access/reviews-admin.api';
import { ReviewCriteriaForm } from './ui/criteria-form';
import { PlatformRatingsForm } from './ui/platform-ratings-form';
import { PlatformReviewForm } from './ui/platform-review-form';
import { ReviewCard, STATUS_NAMES } from './ui/review-card';
import { ReviewSettingsForm } from './ui/review-settings-form';

/** "Avis" (F015): reviews of every source, moderation, replies, criteria and settings. */
@Component({
  selector: 'app-reviews-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [
    ConfirmDialog,
    PlatformRatingsForm,
    PlatformReviewForm,
    ReviewCard,
    ReviewCriteriaForm,
    ReviewSettingsForm,
    RouterLink,
  ],
  template: `
    <section class="mx-auto flex max-w-4xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Avis</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Rien n'apparaît sur le site avant votre validation. Le texte d'un avis ne peut pas être
          modifié. Ajoutez un bloc « Avis » à une page pour les afficher.
        </p>
      </div>
      @if (errors().length > 0) {
        <p class="text-destructive" role="alert">{{ errors().join(' ') }}</p>
      }

      @if (desk(); as d) {
        <div class="flex flex-wrap items-end gap-4 text-sm">
          <label class="flex flex-col gap-1">
            Source
            <select
              #source
              name="filter-source"
              class="h-9 rounded-md border border-input px-2"
              (change)="sourceFilter.set(source.value)"
            >
              <option value="">Toutes</option>
              @for (entry of sources; track entry.value) {
                <option [value]="entry.value">{{ entry.fr }}</option>
              }
            </select>
          </label>
          <label class="flex flex-col gap-1">
            État
            <select
              #status
              name="filter-status"
              class="h-9 rounded-md border border-input px-2"
              (change)="statusFilter.set(status.value)"
            >
              <option value="">Tous</option>
              @for (entry of statuses; track entry[0]) {
                <option [value]="entry[0]">{{ entry[1] }}</option>
              }
            </select>
          </label>
          <p data-testid="waiting">{{ d.reviews.length }} avis, dont {{ waiting() }} à modérer.</p>
        </div>
        <ul class="flex flex-col gap-4">
          @for (review of filtered(); track review.id) {
            <li>
              <app-review-card
                [review]="review"
                (changed)="load()"
                (removed)="toDelete.set($event)"
              />
            </li>
          } @empty {
            <li class="text-sm text-muted-foreground">Aucun avis.</li>
          }
        </ul>

        <details class="rounded-lg border p-4">
          <summary class="cursor-pointer font-semibold">
            Ajouter un avis Airbnb, Booking ou Google
          </summary>
          <app-platform-review-form class="mt-3 block" (changed)="load()" />
        </details>
        <details class="rounded-lg border p-4">
          <summary class="cursor-pointer font-semibold">Notes globales des plateformes</summary>
          <app-platform-ratings-form class="mt-3 block" [ratings]="d.ratings" (changed)="load()" />
        </details>
        <details class="rounded-lg border p-4">
          <summary class="cursor-pointer font-semibold">Critères du formulaire</summary>
          <app-review-criteria-form class="mt-3 block" [criteria]="d.criteria" (changed)="load()" />
        </details>
        <details class="rounded-lg border p-4">
          <summary class="cursor-pointer font-semibold">Réglages et mentions</summary>
          <app-review-settings-form class="mt-3 block" [settings]="d.settings" (changed)="load()" />
        </details>
      }
    </section>

    <app-confirm-dialog
      [open]="toDelete() !== null"
      [title]="'Supprimer l’avis de ' + (toDelete()?.first_name ?? '') + ' ?'"
      description="L'avis, sa réponse et ses e-mails dans le journal d'envoi seront supprimés définitivement."
      confirmLabel="Supprimer"
      [destructive]="true"
      (confirmed)="remove()"
      (cancelled)="toDelete.set(null)"
    />
  `,
})
export class ReviewsPage {
  private readonly api = inject(ReviewsAdminApi);

  protected readonly sources = REVIEW_SOURCES;
  protected readonly statuses = Object.entries(STATUS_NAMES);
  protected readonly desk = signal<ReviewDesk | null>(null);
  protected readonly errors = signal<string[]>([]);
  protected readonly toDelete = signal<AdminReview | null>(null);
  protected readonly sourceFilter = signal('');
  protected readonly statusFilter = signal('');
  protected readonly waiting = computed(
    () => this.desk()?.reviews.filter((review) => review.status === 'waiting').length ?? 0,
  );
  protected readonly filtered = computed(() =>
    (this.desk()?.reviews ?? []).filter(
      (review) =>
        (!this.sourceFilter() || review.source === this.sourceFilter()) &&
        (!this.statusFilter() || review.status === this.statusFilter()),
    ),
  );

  constructor() {
    void this.load();
  }

  protected async load(): Promise<void> {
    try {
      this.desk.set(await firstValueFrom(this.api.desk()));
      this.errors.set([]);
    } catch {
      this.errors.set(['Impossible de charger les avis.']);
    }
  }

  protected async remove(): Promise<void> {
    const review = this.toDelete();
    this.toDelete.set(null);
    if (!review) {
      return;
    }
    try {
      await firstValueFrom(this.api.delete(review.id));
      await this.load();
    } catch (error) {
      this.errors.set(refusals(error));
    }
  }
}
