import { CdkDrag, CdkDropList } from '@angular/cdk/drag-drop';
import { NgTemplateOutlet } from '@angular/common';
import { ChangeDetectionStrategy, Component, inject, input, output, signal } from '@angular/core';
import { HlmInputImports } from '@spartan-ng/helm/input';
import { HlmLabelImports } from '@spartan-ng/helm/label';

import { Lang } from '../../../public/pages/data-access/pages.models';
import { RichTextEditor } from '../../../../shared/rich-text/rich-text-editor';
import { DraftBlock, DraftColumnItem, Localized } from '../data-access/admin-pages.models';
import { blockLabel, emptyText, isFallback } from '../data-access/page-content';
import { thumbnailUrl } from '../../media/data-access/media.api';
import { Media } from '../../media/data-access/media.models';
import { MediaStore } from '../../media/data-access/media.store';
import { MediaPickerDialog } from '../../media/ui/media-picker-dialog';
import { Choice, ChoiceGroup } from '../../../../shared/choice/choice-group';
import { REVIEW_SOURCES, ReviewSource } from '../../../../shared/reviews/scores';

const ALIGNS: readonly Choice<'left' | 'center' | 'right'>[] = [
  { value: 'left', label: 'Gauche' },
  { value: 'center', label: 'Centre' },
  { value: 'right', label: 'Droite' },
];
const HEIGHTS: readonly Choice<'small' | 'medium' | 'large'>[] = [
  { value: 'small', label: 'Petite' },
  { value: 'medium', label: 'Moyenne' },
  { value: 'large', label: 'Grande' },
];
const WIDTHS: readonly Choice<'narrow' | 'wide'>[] = [
  { value: 'narrow', label: 'Étroite' },
  { value: 'wide', label: 'Large' },
];
const IMAGE_POSITIONS: readonly Choice<'left' | 'right'>[] = [
  { value: 'left', label: 'Image à gauche' },
  { value: 'right', label: 'Image à droite' },
];
const RATIOS: readonly Choice<'50-50' | '33-67'>[] = [
  { value: '50-50', label: 'Moitié / moitié' },
  { value: '33-67', label: 'Texte plus large' },
];
const GALLERY_COLUMNS: readonly Choice<number>[] = [
  { value: 2, label: '2' },
  { value: 3, label: '3' },
  { value: 4, label: '4' },
];
const BACKGROUNDS: readonly Choice<'background' | 'muted' | 'primary'>[] = [
  { value: 'background', label: 'Blanc' },
  { value: 'muted', label: 'Gris clair' },
  { value: 'primary', label: 'Couleur du site' },
];
const SPACINGS: readonly Choice<'small' | 'medium' | 'large'>[] = [
  { value: 'small', label: 'Petit' },
  { value: 'medium', label: 'Moyen' },
  { value: 'large', label: 'Grand' },
];

const HERO_MODES: readonly Choice<'image' | 'carousel'>[] = [
  { value: 'image', label: 'Image fixe' },
  { value: 'carousel', label: 'Carrousel' },
];
/** Months side by side on a computer (F004); one at a time on a phone. */
const AVAILABILITY_MONTHS: readonly Choice<number>[] = [
  { value: 1, label: '1' },
  { value: 2, label: '2' },
  { value: 3, label: '3' },
];
/** Presentation of the reviews (F015). */
const REVIEW_LAYOUTS: readonly Choice<'list' | 'carousel'>[] = [
  { value: 'list', label: 'Liste' },
  { value: 'carousel', label: 'Carrousel' },
];
/** Most reviews of a block, as checked by the API (F015). */
const MAX_REVIEWS = 30;
const IMAGE_WIDTHS: readonly Choice<'narrow' | 'wide' | 'full'>[] = [
  { value: 'narrow', label: 'Étroite' },
  { value: 'wide', label: 'Large' },
  { value: 'full', label: 'Toute la largeur' },
];

/** Image fields of the blocks (which one the picker fills). */
type ImageField = 'hero' | 'hero_images' | 'text_image' | 'image' | 'gallery' | 'carousel';

/** Seconds between two photos of a carousel, as checked by the API (F024). */
const INTERVAL_MIN = 3;
const INTERVAL_MAX = 15;

/** Limits checked by the API (F002): hero darkening in percent, 2 to 4 columns. */
const MAX_DARKEN = 80;
const MIN_COLUMNS = 2;
const MAX_COLUMNS = 4;

/** Texts and settings of the selected block, in the language being edited (F023). */
@Component({
  selector: 'app-block-panel',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [
    CdkDrag,
    CdkDropList,
    NgTemplateOutlet,
    HlmInputImports,
    HlmLabelImports,
    ChoiceGroup,
    MediaPickerDialog,
    RichTextEditor,
  ],
  template: `
    @let b = block();
    <div class="flex flex-col gap-5">
      <p class="text-sm text-muted-foreground">
        Bloc « {{ label(b.type) }} » · textes en {{ lang() === 'fr' ? 'français' : 'anglais' }}
      </p>

      @switch (b.type) {
        @case ('hero') {
          <label hlmLabel class="flex flex-col items-start gap-2">
            <span
              >Titre
              @if (untranslated(b.title)) {
                <ng-container *ngTemplateOutlet="todo" />
              }
            </span>
            <input
              #title
              hlmInput
              class="w-full"
              [placeholder]="b.title.fr"
              [value]="b.title[lang()]"
              (input)="patch({ title: text(b.title, title.value) })"
            />
          </label>
          <label hlmLabel class="flex flex-col items-start gap-2">
            Sous-titre
            <input
              #subtitle
              hlmInput
              class="w-full"
              [placeholder]="b.subtitle.fr"
              [value]="b.subtitle[lang()]"
              (input)="patch({ subtitle: text(b.subtitle, subtitle.value) })"
            />
          </label>
          <label hlmLabel class="flex flex-col items-start gap-2">
            Texte du bouton
            <input
              #buttonLabel
              hlmInput
              class="w-full"
              [placeholder]="b.button_label.fr"
              [value]="b.button_label[lang()]"
              (input)="patch({ button_label: text(b.button_label, buttonLabel.value) })"
            />
          </label>
          <label hlmLabel class="flex flex-col items-start gap-2">
            Lien du bouton (commun aux deux langues)
            <input
              #buttonLink
              hlmInput
              class="w-full"
              placeholder="#reserver, /contact ou https://…"
              [value]="b.button_link ?? ''"
              (input)="patch({ button_link: buttonLink.value.trim() || null })"
            />
          </label>
          <app-choice-group
            legend="Fond du bandeau"
            [choices]="heroModes"
            [value]="b.mode"
            (changed)="patch({ mode: $event })"
          />
          @if (b.mode === 'carousel') {
            <ng-container
              *ngTemplateOutlet="
                imagesField;
                context: { $implicit: b.images, field: 'hero_images' }
              "
            />
            <ng-container
              *ngTemplateOutlet="scrolling; context: { autoplay: b.autoplay, interval: b.interval }"
            />
          } @else {
            <ng-container
              *ngTemplateOutlet="imageField; context: { $implicit: b.image, field: 'hero' }"
            />
          }
          <app-choice-group
            legend="Position du texte"
            [choices]="aligns"
            [value]="b.align"
            (changed)="patch({ align: $event })"
          />
          <app-choice-group
            legend="Hauteur"
            [choices]="heights"
            [value]="b.height"
            (changed)="patch({ height: $event })"
          />
          <label hlmLabel class="flex flex-col items-start gap-2">
            Assombrir l’image : {{ b.darken }} %
            <input
              #darken
              class="w-full accent-primary"
              type="range"
              min="0"
              step="10"
              [max]="maxDarken"
              [value]="b.darken"
              (input)="patch({ darken: +darken.value })"
            />
          </label>
        }
        @case ('text') {
          <div class="flex flex-col gap-2">
            <span class="text-sm font-medium">
              Texte
              @if (untranslated(b.body)) {
                <ng-container *ngTemplateOutlet="todo" />
              }
            </span>
            <app-rich-text-editor
              label="Texte"
              [value]="b.body[lang()]"
              (valueChange)="patch({ body: text(b.body, $event) })"
            />
          </div>
          <app-choice-group
            legend="Largeur"
            [choices]="widths"
            [value]="b.width"
            (changed)="patch({ width: $event })"
          />
          <app-choice-group
            legend="Alignement"
            [choices]="aligns"
            [value]="b.align"
            (changed)="patch({ align: $event })"
          />
        }
        @case ('text_image') {
          <div class="flex flex-col gap-2">
            <span class="text-sm font-medium">
              Texte
              @if (untranslated(b.body)) {
                <ng-container *ngTemplateOutlet="todo" />
              }
            </span>
            <app-rich-text-editor
              label="Texte"
              [value]="b.body[lang()]"
              (valueChange)="patch({ body: text(b.body, $event) })"
            />
          </div>
          <ng-container
            *ngTemplateOutlet="imageField; context: { $implicit: b.image, field: 'text_image' }"
          />
          <app-choice-group
            legend="Position de l’image"
            [choices]="imagePositions"
            [value]="b.image_position"
            (changed)="patch({ image_position: $event })"
          />
          <app-choice-group
            legend="Proportions"
            [choices]="ratios"
            [value]="b.ratio"
            (changed)="patch({ ratio: $event })"
          />
        }
        @case ('columns') {
          @for (item of b.items; track $index; let i = $index) {
            <fieldset class="flex flex-col gap-3 rounded-md border p-3">
              <legend class="px-1 text-sm font-medium">Colonne {{ i + 1 }}</legend>
              <label hlmLabel class="flex flex-col items-start gap-2">
                <span
                  >Titre
                  @if (untranslated(item.title)) {
                    <ng-container *ngTemplateOutlet="todo" />
                  }
                </span>
                <input
                  #columnTitle
                  hlmInput
                  class="w-full"
                  [placeholder]="item.title.fr"
                  [value]="item.title[lang()]"
                  (input)="setColumn(b.items, i, { title: text(item.title, columnTitle.value) })"
                />
              </label>
              <app-rich-text-editor
                [label]="'Texte de la colonne ' + (i + 1)"
                [value]="item.body[lang()]"
                (valueChange)="setColumn(b.items, i, { body: text(item.body, $event) })"
              />
              @if (b.items.length > minColumns) {
                <button
                  type="button"
                  class="self-start text-sm text-destructive hover:underline"
                  (click)="patch({ items: without(b.items, i) })"
                >
                  Retirer la colonne {{ i + 1 }}
                </button>
              }
            </fieldset>
          }
          @if (b.items.length < maxColumns) {
            <button
              type="button"
              class="self-start text-sm text-primary hover:underline"
              (click)="patch({ items: withNewColumn(b.items) })"
            >
              + Ajouter une colonne
            </button>
          }
          <app-choice-group
            legend="Alignement du texte"
            [choices]="aligns"
            [value]="b.align"
            (changed)="patch({ align: $event })"
          />
        }
        @case ('gallery') {
          <ng-container
            *ngTemplateOutlet="imagesField; context: { $implicit: b.images, field: 'gallery' }"
          />
          <app-choice-group
            legend="Colonnes sur ordinateur"
            [choices]="galleryColumns"
            [value]="b.columns"
            (changed)="patch({ columns: $event })"
          />
        }
        @case ('image') {
          <ng-container
            *ngTemplateOutlet="imageField; context: { $implicit: b.image, field: 'image' }"
          />
          <p class="text-xs text-muted-foreground">
            La légende se règle dans la médiathèque, avec la photo.
          </p>
          <app-choice-group
            legend="Largeur"
            [choices]="imageWidths"
            [value]="b.width"
            (changed)="patch({ width: $event })"
          />
        }
        @case ('carousel') {
          <ng-container
            *ngTemplateOutlet="imagesField; context: { $implicit: b.images, field: 'carousel' }"
          />
          <app-choice-group
            legend="Hauteur"
            [choices]="heights"
            [value]="b.height"
            (changed)="patch({ height: $event })"
          />
          <ng-container
            *ngTemplateOutlet="scrolling; context: { autoplay: b.autoplay, interval: b.interval }"
          />
        }
        @case ('availability') {
          <p class="text-sm text-muted-foreground">
            Calendrier des nuits libres avec le prix du site, et devis exact. Les prix se règlent
            dans « Tarifs », les conditions dans « Règles du gîte ».
          </p>
          <app-choice-group
            legend="Mois affichés sur ordinateur"
            [choices]="availabilityMonths"
            [value]="b.months"
            (changed)="patch({ months: $event })"
          />
        }
        @case ('contact') {
          <p class="text-sm text-muted-foreground">
            Formulaire de contact. Les messages arrivent dans « Messages reçus » et par e-mail ; les
            textes des e-mails se règlent dans « Modèles de messages ».
          </p>
        }
        @case ('reviews') {
          <p class="text-sm text-muted-foreground">
            Les avis validés et cochés « Afficher sur le site » dans « Avis », du plus récent au
            plus ancien.
          </p>
          <label class="flex flex-col gap-1 text-sm">
            Nombre d'avis au maximum (1 à {{ maxReviews }})
            <input
              #reviewCount
              class="h-9 w-20 rounded-md border border-input px-2"
              type="number"
              name="review-count"
              min="1"
              [max]="maxReviews"
              [value]="b.count"
              (change)="setReviewCount(reviewCount)"
            />
          </label>
          <fieldset class="text-sm">
            <legend class="mb-1">Sources</legend>
            @for (source of reviewSources; track source.value) {
              <label class="mr-3 inline-flex items-center gap-1">
                <input
                  #picked
                  type="checkbox"
                  [checked]="b.sources.includes(source.value)"
                  [disabled]="b.sources.length === 1 && b.sources.includes(source.value)"
                  (change)="pickSource(b.sources, source.value, picked.checked)"
                />
                {{ source.fr }}
              </label>
            }
          </fieldset>
          <label class="flex items-center gap-2 text-sm">
            <input
              #averages
              type="checkbox"
              [checked]="b.averages"
              (change)="patch({ averages: averages.checked })"
            />
            Afficher la moyenne de chaque source
          </label>
          <app-choice-group
            legend="Présentation"
            [choices]="reviewLayouts"
            [value]="b.layout"
            (changed)="patch({ layout: $event })"
          />
        }
      }

      <hr />
      <app-choice-group
        legend="Fond"
        [choices]="backgrounds"
        [value]="b.background"
        (changed)="patch({ background: $event })"
      />
      <app-choice-group
        legend="Espacement"
        [choices]="spacings"
        [value]="b.spacing"
        (changed)="patch({ spacing: $event })"
      />
      <label class="flex items-center gap-2 text-sm">
        <input
          #visible
          type="checkbox"
          class="size-4 accent-primary"
          [checked]="b.visible"
          (change)="patch({ visible: visible.checked })"
        />
        Afficher ce bloc sur le site
      </label>
      <label class="flex items-center gap-2 text-sm">
        <input
          #hideOnMobile
          type="checkbox"
          class="size-4 accent-primary"
          [checked]="b.hide_on_mobile"
          (change)="patch({ hide_on_mobile: hideOnMobile.checked })"
        />
        Masquer sur téléphone
      </label>
    </div>

    <ng-template #scrolling let-autoplay="autoplay" let-interval="interval">
      <label class="flex items-center gap-2 text-sm">
        <input
          #auto
          type="checkbox"
          class="size-4 accent-primary"
          [checked]="autoplay"
          (change)="patch({ autoplay: auto.checked })"
        />
        Défilement automatique
      </label>
      @if (autoplay) {
        <label class="flex flex-col items-start gap-2 text-sm font-medium">
          Une photo toutes les {{ interval }} secondes
          <input
            #delay
            class="w-full accent-primary"
            type="range"
            step="1"
            [min]="intervalMin"
            [max]="intervalMax"
            [value]="interval"
            (input)="patch({ interval: +delay.value })"
          />
        </label>
      }
    </ng-template>

    <ng-template #imagesField let-ids let-field="field">
      <div class="flex flex-col gap-2">
        <span class="text-sm font-medium">Photos (glissez pour changer l’ordre)</span>
        <ul
          class="grid grid-cols-3 gap-2"
          cdkDropList
          cdkDropListOrientation="mixed"
          aria-label="Photos de la galerie"
          (cdkDropListDropped)="moveImage(ids, $event.previousIndex, $event.currentIndex)"
        >
          @for (id of ids; track id; let i = $index; let last = $last) {
            <li cdkDrag class="relative overflow-hidden rounded-md border bg-background">
              @if (mediaOf(id); as media) {
                <img
                  class="aspect-square w-full object-cover"
                  [src]="thumbnail(media)"
                  [alt]="media.alt.fr"
                  [style.object-position]="media.focal.x + '% ' + media.focal.y + '%'"
                />
              } @else {
                <div
                  class="flex aspect-square items-center justify-center bg-muted p-1 text-center text-xs"
                >
                  Image introuvable
                </div>
              }
              <div class="absolute inset-x-0 bottom-0 flex justify-between bg-background/90 p-0.5">
                <button
                  type="button"
                  class="rounded px-1 text-xs hover:bg-muted disabled:opacity-40"
                  [attr.aria-label]="'Avancer la photo ' + (i + 1)"
                  [disabled]="i === 0"
                  (click)="moveImage(ids, i, i - 1)"
                >
                  ←
                </button>
                <button
                  type="button"
                  class="rounded px-1 text-xs text-destructive hover:bg-muted"
                  [attr.aria-label]="'Retirer la photo ' + (i + 1)"
                  (click)="patch({ images: withoutImage(ids, i) })"
                >
                  ✕
                </button>
                <button
                  type="button"
                  class="rounded px-1 text-xs hover:bg-muted disabled:opacity-40"
                  [attr.aria-label]="'Reculer la photo ' + (i + 1)"
                  [disabled]="last"
                  (click)="moveImage(ids, i, i + 1)"
                >
                  →
                </button>
              </div>
            </li>
          }
        </ul>
        <button
          type="button"
          class="self-start text-sm text-primary hover:underline"
          (click)="openPicker(field)"
        >
          + Ajouter des photos
        </button>
        @if (field !== 'gallery' && ids.length < 2) {
          <p class="text-xs text-amber-900" role="status">
            Un carrousel a besoin d’au moins 2 photos pour être enregistré.
          </p>
        }
      </div>
    </ng-template>

    <ng-template #imageField let-id let-field="field">
      <div class="flex flex-col gap-2">
        <span class="text-sm font-medium">Image</span>
        @if (id !== null) {
          @if (mediaOf(id); as media) {
            <img
              class="aspect-video w-full rounded-md object-cover"
              [src]="thumbnail(media)"
              [alt]="media.alt.fr"
              [style.object-position]="media.focal.x + '% ' + media.focal.y + '%'"
            />
            @if (media.missing_alt) {
              <p class="text-xs text-amber-900">
                Texte alternatif manquant : complétez-le dans la médiathèque.
              </p>
            }
          } @else {
            <p class="rounded-md bg-muted p-3 text-sm">Image introuvable dans la médiathèque.</p>
          }
        }
        <div class="flex gap-3">
          <button
            type="button"
            class="text-sm text-primary hover:underline"
            (click)="openPicker(field)"
          >
            {{ id === null ? 'Choisir une image' : 'Changer l’image' }}
          </button>
          @if (id !== null) {
            <button
              type="button"
              class="text-sm text-destructive hover:underline"
              (click)="patch({ image: null })"
            >
              Retirer
            </button>
          }
        </div>
      </div>
    </ng-template>

    <app-media-picker-dialog
      [open]="picker() !== null"
      [multiple]="isList(picker())"
      (chosen)="onChosen($event)"
      (closed)="picker.set(null)"
    />

    <ng-template #todo>
      <span class="ml-1 rounded-full bg-amber-100 px-2 py-0.5 text-xs text-amber-900">
        non traduit
      </span>
    </ng-template>
  `,
})
export class BlockPanel {
  readonly block = input.required<DraftBlock>();
  readonly lang = input.required<Lang>();
  readonly changed = output<DraftBlock>();

  protected readonly aligns = ALIGNS;
  protected readonly heights = HEIGHTS;
  protected readonly widths = WIDTHS;
  protected readonly imagePositions = IMAGE_POSITIONS;
  protected readonly ratios = RATIOS;
  protected readonly galleryColumns = GALLERY_COLUMNS;
  protected readonly backgrounds = BACKGROUNDS;
  protected readonly spacings = SPACINGS;
  protected readonly maxDarken = MAX_DARKEN;
  protected readonly minColumns = MIN_COLUMNS;
  protected readonly maxColumns = MAX_COLUMNS;
  protected readonly heroModes = HERO_MODES;
  protected readonly imageWidths = IMAGE_WIDTHS;
  protected readonly availabilityMonths = AVAILABILITY_MONTHS;
  protected readonly maxReviews = MAX_REVIEWS;
  protected readonly reviewSources = REVIEW_SOURCES;
  protected readonly reviewLayouts = REVIEW_LAYOUTS;
  protected readonly intervalMin = INTERVAL_MIN;
  protected readonly intervalMax = INTERVAL_MAX;
  protected readonly label = blockLabel;

  private readonly media = inject(MediaStore);
  /** Which image field the picker is open for. */
  protected readonly picker = signal<ImageField | null>(null);

  constructor() {
    void this.media.ensureLoaded();
  }

  protected mediaOf(id: number): Media | undefined {
    return this.media.byId().get(id);
  }

  protected setReviewCount(field: HTMLInputElement): void {
    const count = Math.min(MAX_REVIEWS, Math.max(1, Math.round(Number(field.value)) || 1));
    field.value = String(count);
    this.patch({ count });
  }

  protected pickSource(
    sources: readonly ReviewSource[],
    source: ReviewSource,
    picked: boolean,
  ): void {
    this.patch({
      sources: REVIEW_SOURCES.map((entry) => entry.value).filter((value) =>
        value === source ? picked : sources.includes(value),
      ),
    });
  }

  protected thumbnail(media: Media): string {
    return thumbnailUrl(media, 480);
  }

  protected openPicker(field: ImageField): void {
    this.picker.set(field);
  }

  /** Fields holding several photos (the picker then lets the owner tick several). */
  protected isList(field: ImageField | null): boolean {
    return field === 'gallery' || field === 'carousel' || field === 'hero_images';
  }

  protected onChosen(ids: number[]): void {
    const block = this.block();
    if (this.isList(this.picker()) && 'images' in block) {
      this.patch({ images: [...block.images, ...ids.filter((id) => !block.images.includes(id))] });
    } else if ('image' in block) {
      this.patch({ image: ids[0] ?? null });
    }
    this.picker.set(null);
  }

  protected moveImage(images: number[], from: number, to: number): void {
    if (to < 0 || to >= images.length || from === to) {
      return;
    }
    const next = [...images];
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    this.patch({ images: next });
  }

  protected withoutImage(images: number[], index: number): number[] {
    return images.filter((_, i) => i !== index);
  }

  protected patch(changes: Partial<DraftBlock>): void {
    this.changed.emit({ ...this.block(), ...changes } as DraftBlock);
  }

  /** The localized text with the language being edited replaced. */
  protected text(current: Localized, value: string): Localized {
    return { ...current, [this.lang()]: value };
  }

  protected untranslated(text: Localized): boolean {
    return isFallback(text, this.lang());
  }

  protected setColumn(
    items: DraftColumnItem[],
    index: number,
    changes: Partial<DraftColumnItem>,
  ): void {
    this.patch({ items: items.map((item, i) => (i === index ? { ...item, ...changes } : item)) });
  }

  protected without(items: DraftColumnItem[], index: number): DraftColumnItem[] {
    return items.filter((_, i) => i !== index);
  }

  protected withNewColumn(items: DraftColumnItem[]): DraftColumnItem[] {
    return [...items, { title: emptyText(), body: emptyText() }];
  }
}
