import { ChangeDetectionStrategy, Component, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { PublicBlock } from '../../public/pages/data-access/pages.models';
import { PagesApi } from '../../public/pages/data-access/pages.api';
import { BlockRenderer } from '../../public/pages/ui/blocks/block-renderer';
import { ConfirmDialog } from '../../../shared/confirm/confirm-dialog';
import { PublishedTheme } from '../../../shared/theme/published-theme';
import { ORIGINAL_THEME, THEMES, Theme, themeStyle } from '../../../shared/theme/themes';
import { AppearanceApi } from './appearance.api';

/**
 * "Apparence" (F020, ADR-0028): the owners choose a light theme, see the published home page
 * in its colours, then publish it after confirmation.
 */
@Component({
  selector: 'app-appearance-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports, BlockRenderer, ConfirmDialog],
  template: `
    <section class="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Apparence</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Choisissez les couleurs du site. Chaque thème est vérifié pour que les textes restent
          lisibles. Rien ne change pour les visiteurs avant la publication.
        </p>
      </div>

      <fieldset class="flex flex-col gap-3">
        <legend class="mb-2 font-semibold">Thèmes</legend>
        <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
          @for (theme of themes; track theme.code) {
            <label
              class="flex cursor-pointer flex-col gap-2 rounded-lg border p-3 text-sm has-[:checked]:border-primary has-[:checked]:ring-2 has-[:checked]:ring-ring/50 has-[:focus-visible]:ring-2"
              [attr.data-theme]="theme.code"
            >
              <span class="flex items-center gap-2">
                <input
                  type="radio"
                  name="theme"
                  [value]="theme.code"
                  [checked]="selected().code === theme.code"
                  (change)="selected.set(theme)"
                />
                <span class="font-medium">{{ theme.label }}</span>
              </span>
              <span class="flex gap-1" aria-hidden="true" [attr.style]="style(theme)">
                <span class="h-6 flex-1 rounded-sm bg-primary"></span>
                <span class="h-6 flex-1 rounded-sm border bg-muted"></span>
                <span class="h-6 flex-1 rounded-sm bg-foreground"></span>
              </span>
              <span class="text-xs text-muted-foreground">
                @if (theme.code === published().code) {
                  Publié
                } @else if (theme.code === original.code) {
                  Thème d'origine
                }
              </span>
            </label>
          }
        </div>
      </fieldset>

      <div class="flex flex-wrap items-center gap-3">
        <button
          hlmBtn
          type="button"
          [disabled]="busy() || selected().code === published().code"
          (click)="asking.set(selected())"
        >
          Publier « {{ selected().label }} »
        </button>
        <button
          hlmBtn
          variant="outline"
          type="button"
          [disabled]="busy() || published().code === original.code"
          (click)="asking.set(original)"
        >
          Revenir au thème d'origine
        </button>
        @if (done()) {
          <span class="text-sm text-muted-foreground" role="status">{{ done() }}</span>
        }
      </div>
      @if (error()) {
        <p class="text-sm text-destructive" role="alert">{{ error() }}</p>
      }

      <section class="flex flex-col gap-2" aria-labelledby="preview-title">
        <h2 id="preview-title" class="font-semibold">
          Aperçu de la page d'accueil : {{ selected().label }}
        </h2>
        <div
          class="@container overflow-hidden rounded-lg border bg-background text-foreground"
          data-testid="preview"
          [attr.style]="style(selected())"
          inert
        >
          @for (block of blocks(); track block.id) {
            <app-block-renderer [block]="block" />
          } @empty {
            <div class="flex flex-col gap-3 p-6">
              <p class="text-lg font-semibold">La Petite Grange</p>
              <p class="text-muted-foreground">
                {{ homeMissing() ? "Aucune page d'accueil publiée : exemple de texte." : '…' }}
              </p>
              <span class="w-fit rounded-md bg-primary px-4 py-2 text-primary-foreground">
                Réserver
              </span>
            </div>
          }
        </div>
      </section>
    </section>

    <app-confirm-dialog
      [open]="asking() !== null"
      [title]="'Publier le thème « ' + (asking()?.label ?? '') + ' » ?'"
      description="Tout le site, vu par chaque visiteur, prend ces couleurs tout de suite."
      confirmLabel="Publier"
      (confirmed)="publish()"
      (cancelled)="asking.set(null)"
    />
  `,
})
export class AppearancePage {
  private readonly api = inject(AppearanceApi);
  private readonly pages = inject(PagesApi);
  private readonly current = inject(PublishedTheme);

  protected readonly themes = THEMES;
  protected readonly original = ORIGINAL_THEME;
  protected readonly published = this.current.theme;
  /** Theme shown in the preview. */
  protected readonly selected = signal<Theme>(this.current.theme());
  /** Theme to publish once confirmed. */
  protected readonly asking = signal<Theme | null>(null);
  protected readonly busy = signal(false);
  protected readonly done = signal('');
  protected readonly error = signal('');
  protected readonly blocks = signal<PublicBlock[]>([]);
  protected readonly homeMissing = signal(false);

  protected readonly style = themeStyle;

  constructor() {
    void this.loadHome();
  }

  protected async publish(): Promise<void> {
    const theme = this.asking();
    this.asking.set(null);
    if (!theme) {
      return;
    }
    this.busy.set(true);
    this.done.set('');
    this.error.set('');
    try {
      await firstValueFrom(this.api.publish(theme.code));
      this.current.apply(theme);
      this.selected.set(theme);
      this.done.set(`Thème « ${theme.label} » publié.`);
    } catch {
      this.error.set("La publication a échoué : le thème n'a pas changé. Réessayez.");
    } finally {
      this.busy.set(false);
    }
  }

  private async loadHome(): Promise<void> {
    try {
      this.blocks.set((await firstValueFrom(this.pages.home('fr'))).blocks);
    } catch {
      this.homeMissing.set(true);
    }
  }
}
