import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ShareImage } from '../../public/pages/data-access/pages.models';
import { MediaPickerDialog } from '../media/ui/media-picker-dialog';
import { ApiErrorBody } from '../pages/data-access/admin-pages.models';
import { SearchChangeEntry, SearchSettings, SeoApi } from './data-access/seo.api';

/** The form as typed. */
interface SearchDraft {
  street: string;
  postalCode: string;
  locality: string;
  region: string;
  country: string;
  latitude: string;
  longitude: string;
  telephone: string;
  priceRange: string;
  shareImage: number | null;
}

function draftOf(settings: SearchSettings): SearchDraft {
  return {
    street: settings.street,
    postalCode: settings.postal_code,
    locality: settings.locality,
    region: settings.region,
    country: settings.country,
    latitude: settings.coordinates ? String(settings.coordinates.latitude) : '',
    longitude: settings.coordinates ? String(settings.coordinates.longitude) : '',
    telephone: settings.telephone,
    priceRange: settings.price_range,
    shareImage: settings.share_image,
  };
}

/** A decimal number typed with a dot or a comma, `null` otherwise. */
function decimal(text: string): number | null {
  const value = text.trim().replace(',', '.');
  return /^-?\d+(\.\d+)?$/.test(value) ? Number(value) : null;
}

/** The form → the settings, or the problems to fix (the API checks everything again). */
export function settingsFrom(draft: SearchDraft): {
  settings: SearchSettings | null;
  errors: string[];
} {
  const errors: string[] = [];
  let coordinates: SearchSettings['coordinates'] = null;
  const typed = [draft.latitude, draft.longitude].filter((text) => text.trim() !== '').length;
  if (typed === 1) {
    errors.push('Coordonnées : la latitude et la longitude, ou aucune des deux.');
  } else if (typed === 2) {
    const latitude = decimal(draft.latitude);
    const longitude = decimal(draft.longitude);
    if (latitude === null || longitude === null) {
      errors.push('Coordonnées : des nombres décimaux, par exemple 45,123456.');
    } else {
      coordinates = { latitude, longitude };
    }
  }
  if (errors.length > 0) {
    return { settings: null, errors };
  }
  return {
    errors,
    settings: {
      street: draft.street,
      postal_code: draft.postalCode,
      locality: draft.locality,
      region: draft.region,
      country: draft.country,
      coordinates,
      telephone: draft.telephone,
      price_range: draft.priceRange,
      share_image: draft.shareImage,
    },
  };
}

type TextField = Exclude<keyof SearchDraft, 'shareImage'>;

const TEXT_FIELDS: readonly {
  key: TextField;
  label: string;
  hint?: string;
}[] = [
  { key: 'street', label: 'Rue', hint: 'Facultatif : laissez vide pour ne pas la montrer.' },
  { key: 'postalCode', label: 'Code postal' },
  { key: 'locality', label: 'Ville' },
  { key: 'region', label: 'Région' },
  { key: 'country', label: 'Pays (code à deux lettres, FR pour la France)' },
  { key: 'latitude', label: 'Latitude', hint: 'Facultatif, par exemple 45,123456.' },
  { key: 'longitude', label: 'Longitude' },
  { key: 'telephone', label: 'Téléphone', hint: 'Facultatif : visible par tous.' },
  { key: 'priceRange', label: 'Fourchette de prix', hint: 'Par exemple « 80 - 130 € ».' },
];

/**
 * "Référencement" (F028, ADR-0030): what search engines and sharing previews show of the
 * cottage, with the history of the changes.
 */
@Component({
  selector: 'app-seo-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [DatePipe, RouterLink, HlmButtonImports, MediaPickerDialog],
  template: `
    <section class="mx-auto flex max-w-3xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Référencement</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Ce que les moteurs de recherche et les aperçus de partage montrent du gîte. Le titre et la
          description de chaque page se règlent dans
          <a routerLink="/admin/pages" class="underline">Pages du site</a>.
        </p>
      </div>

      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger le référencement.</p>
      }

      @if (indexing() !== null) {
        <p
          class="rounded-lg border p-3 text-sm"
          [class.border-amber-500]="!indexing()"
          data-testid="indexing"
        >
          @if (indexing()) {
            Les moteurs de recherche peuvent indexer le site.
          } @else {
            Le site est caché aux moteurs de recherche (réglage du serveur
            <code>SEARCH_INDEXING</code>). Les pages ne seront pas trouvées tant qu'il n'est pas
            activé.
          }
        </p>
      }

      @if (draft(); as d) {
        <form class="flex flex-col gap-6" (submit)="$event.preventDefault(); save()">
          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Adresse et contact</legend>
            <p class="text-sm text-muted-foreground">
              Sans ville ni pays, Google ne reçoit pas la fiche du gîte.
            </p>
            @for (field of fields; track field.key) {
              <label class="flex flex-col gap-1 text-sm">
                {{ field.label }}
                <input
                  #input
                  class="h-9 rounded-md border border-input px-2"
                  [name]="field.key"
                  [value]="d[field.key]"
                  (input)="setText(field.key, input.value)"
                />
                @if (field.hint) {
                  <span class="text-xs text-muted-foreground">{{ field.hint }}</span>
                }
              </label>
            }
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Image de partage</legend>
            <p class="text-sm text-muted-foreground">
              Montrée quand une page sans photo est partagée (messagerie, réseaux sociaux).
            </p>
            <div class="flex flex-wrap gap-2">
              <button hlmBtn variant="outline" type="button" (click)="picking.set(true)">
                {{ d.shareImage === null ? 'Choisir une photo' : 'Changer de photo' }}
              </button>
              @if (d.shareImage !== null) {
                <button hlmBtn variant="outline" type="button" (click)="setImage(null)">
                  Retirer la photo
                </button>
              }
            </div>
          </fieldset>

          <section class="flex flex-col gap-2" aria-labelledby="card-title">
            <h2 id="card-title" class="font-semibold">Aperçu d'un partage</h2>
            <div class="max-w-md overflow-hidden rounded-lg border" data-testid="share-card">
              @if (cardImage(); as image) {
                <img class="aspect-[1.91/1] w-full object-cover" [src]="image.url" alt="" />
              } @else if (d.shareImage !== null) {
                <p class="bg-muted p-6 text-center text-sm text-muted-foreground">
                  La photo s'affichera après l'enregistrement.
                </p>
              }
              <div class="flex flex-col gap-1 p-3">
                <span class="text-xs text-muted-foreground uppercase">{{ host }}</span>
                <span class="font-semibold">La Petite Grange</span>
                <span class="text-sm text-muted-foreground">
                  {{ d.locality || 'Ville non renseignée' }}
                </span>
              </div>
            </div>
          </section>

          @if (errors().length > 0) {
            <ul class="list-inside list-disc text-sm text-destructive" role="alert">
              @for (error of errors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
          <div class="flex flex-wrap items-center gap-3">
            <button hlmBtn type="submit" [disabled]="busy() || !dirty()">Valider</button>
            @if (dirty()) {
              <button hlmBtn variant="outline" type="button" (click)="reset()">Annuler</button>
              <span class="text-xs text-amber-900" data-testid="unsaved">
                Modifications non enregistrées
              </span>
            } @else if (saved()) {
              <span class="text-sm text-muted-foreground" role="status">
                Référencement enregistré.
              </span>
            }
          </div>
        </form>

        <details class="rounded-lg border p-3" (toggle)="loadHistory()">
          <summary class="cursor-pointer font-semibold">Historique des modifications</summary>
          <ul class="mt-2 flex flex-col gap-1 text-sm" aria-label="Historique du référencement">
            @for (entry of history(); track $index) {
              <li>
                {{ entry.description }} · {{ entry.author ?? 'compte supprimé' }} ·
                <span class="text-muted-foreground">{{ entry.at | date: 'dd/MM/yyyy HH:mm' }}</span>
              </li>
            } @empty {
              <li class="text-muted-foreground">Aucune modification.</li>
            }
          </ul>
        </details>
      }
    </section>

    <app-media-picker-dialog
      [open]="picking()"
      (chosen)="setImage($event[0] ?? null)"
      (closed)="picking.set(false)"
    />
  `,
})
export class SeoPage {
  private readonly api = inject(SeoApi);

  protected readonly fields = TEXT_FIELDS;
  protected readonly host = globalThis.location?.host ?? '';

  private readonly saved$ = signal<SearchSettings | null>(null);
  private readonly savedImage = signal<ShareImage | null>(null);
  protected readonly draft = signal<SearchDraft | null>(null);
  protected readonly indexing = signal<boolean | null>(null);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly saved = signal(false);
  protected readonly picking = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly history = signal<SearchChangeEntry[]>([]);

  protected readonly dirty = computed(() => {
    const saved = this.saved$();
    const draft = this.draft();
    return (
      saved !== null && draft !== null && JSON.stringify(draftOf(saved)) !== JSON.stringify(draft)
    );
  });

  /** The saved sharing image, while the draft still points at it. */
  protected readonly cardImage = computed(() =>
    this.draft()?.shareImage === this.saved$()?.share_image ? this.savedImage() : null,
  );

  constructor() {
    void this.load();
  }

  protected patch(changes: Partial<SearchDraft>): void {
    this.draft.update((draft) => (draft ? { ...draft, ...changes } : draft));
    this.saved.set(false);
  }

  protected setText(key: TextField, value: string): void {
    this.patch({ [key]: value });
  }

  protected setImage(id: number | null): void {
    this.picking.set(false);
    this.patch({ shareImage: id });
  }

  protected reset(): void {
    const saved = this.saved$();
    if (saved) {
      this.draft.set(draftOf(saved));
    }
    this.errors.set([]);
  }

  protected async save(): Promise<void> {
    const draft = this.draft();
    if (!draft) {
      return;
    }
    const { settings, errors } = settingsFrom(draft);
    this.errors.set(errors);
    if (!settings) {
      return;
    }
    this.busy.set(true);
    try {
      await firstValueFrom(this.api.save(settings));
      await this.load();
      this.saved.set(true);
      if (this.history().length > 0) {
        await this.loadHistory();
      }
    } catch (error) {
      this.errors.set(errorMessages(error));
    } finally {
      this.busy.set(false);
    }
  }

  protected async loadHistory(): Promise<void> {
    try {
      this.history.set(await firstValueFrom(this.api.history()));
    } catch {
      this.history.set([]);
    }
  }

  private async load(): Promise<void> {
    try {
      const screen = await firstValueFrom(this.api.screen());
      this.saved$.set(screen.settings);
      this.savedImage.set(screen.share_image);
      this.indexing.set(screen.indexing);
      this.draft.set(draftOf(screen.settings));
      this.loadError.set(false);
    } catch {
      this.loadError.set(true);
    }
  }
}

function errorMessages(error: unknown): string[] {
  const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
  const details = body?.error?.details ?? [];
  if (details.length > 0) {
    return details;
  }
  return [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'];
}
