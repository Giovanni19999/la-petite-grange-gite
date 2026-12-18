import { ChangeDetectionStrategy, Component, inject, input, output, signal } from '@angular/core';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ConfirmDialog } from '../../../../shared/confirm/confirm-dialog';
import { formatShort } from '../../../../shared/dates/dates';
import { KeptData, StatisticsApi, statisticsErrors } from '../data-access/statistics.api';

/** History before the site and retention of the guests' data (F018). */
@Component({
  selector: 'app-kept-data',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'flex flex-col gap-6' },
  imports: [HlmButtonImports, ConfirmDialog],
  template: `
    <section class="flex flex-col gap-4 rounded-lg border p-4 text-sm">
      <h2 class="text-lg font-semibold">Années avant le site</h2>
      <p class="text-muted-foreground">
        Ajoutez vos anciens séjours pour comparer les années. Téléchargez le modèle, recopiez-y les
        colonnes des exports de vos comptes Airbnb et Booking (sans le nom des voyageurs), puis
        envoyez-le. Seuls la plateforme et les dates sont obligatoires. Renvoyer un fichier met à
        jour ses séjours, sans doublon, et ne ferme aucune date.
      </p>
      <form
        class="flex flex-wrap items-end gap-3"
        aria-label="Historique"
        (submit)="$event.preventDefault(); send(file)"
      >
        <a hlmBtn variant="outline" size="sm" [href]="modelUrl" download>Télécharger le modèle</a>
        <label class="flex flex-col gap-1">
          Fichier rempli (CSV)
          <input #file type="file" name="history" accept=".csv,text/csv" class="max-w-full" />
        </label>
        <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
      </form>
      @if (imported()) {
        <p role="status">{{ imported() }}</p>
      }
      @if (importErrors().length > 0) {
        <ul
          class="list-inside list-disc text-destructive"
          role="alert"
          data-testid="history-errors"
        >
          <li>Rien n'a été enregistré.</li>
          @for (error of importErrors(); track $index) {
            <li>{{ error }}</li>
          }
        </ul>
      }
      @if (kept().history.length > 0) {
        <ul class="flex flex-col divide-y rounded-md border" data-testid="history">
          @for (line of kept().history; track line.channel) {
            <li class="flex flex-wrap items-center justify-between gap-2 p-3">
              <span>
                <strong>{{ name(line.channel) }}</strong> : {{ line.stays }} séjour(s), du
                {{ short(line.first) }} au {{ short(line.last) }}
              </span>
              <button
                hlmBtn
                variant="outline"
                size="sm"
                type="button"
                [disabled]="busy()"
                (click)="deleting.set(line.channel)"
              >
                Supprimer
              </button>
            </li>
          }
        </ul>
      }
    </section>

    <form
      class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
      aria-label="Données des voyageurs"
      (submit)="$event.preventDefault(); askYears(years.value)"
    >
      <h2 class="text-lg font-semibold">Données des voyageurs</h2>
      <p class="text-muted-foreground">
        Après ce délai sans nouveau séjour, le nom, les coordonnées, les messages et les notes d'un
        voyageur sont effacés pour toujours. Les dates et les montants restent : les statistiques ne
        changent pas. Gardez à part les documents dont votre comptabilité a besoin.
      </p>
      <div class="flex flex-wrap items-end gap-3">
        <label class="flex flex-col gap-1">
          Années après le dernier séjour (1 à 10)
          <input
            #years
            class="h-9 w-24 rounded-md border border-input px-2 text-right"
            name="years"
            inputmode="numeric"
            [value]="kept().retention_years"
          />
        </label>
        <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
        @if (yearsSaved()) {
          <span class="text-muted-foreground" role="status">Enregistré.</span>
        }
      </div>
      @if (yearsError()) {
        <p class="text-destructive" role="alert">{{ yearsError() }}</p>
      }
    </form>

    <app-confirm-dialog
      [open]="deleting() !== ''"
      title="Supprimer cet historique ?"
      [description]="
        'Les séjours ajoutés par fichier pour ' +
        name(deleting()) +
        ' sortent des statistiques. Les réservations du site et des plateformes ne changent pas.'
      "
      confirmLabel="Supprimer"
      [destructive]="true"
      (confirmed)="remove()"
      (cancelled)="deleting.set('')"
    />
    <app-confirm-dialog
      [open]="shorter() !== null"
      title="Garder les données moins longtemps ?"
      [description]="shorterText()"
      confirmLabel="Effacer après ce délai"
      [destructive]="true"
      (confirmed)="saveYears(shorter()!)"
      (cancelled)="shorter.set(null)"
    />
  `,
})
export class KeptDataPanel {
  private readonly api = inject(StatisticsApi);

  readonly kept = input.required<KeptData>();
  /** Names by code of channel. */
  readonly channels = input.required<ReadonlyMap<string, string>>();
  /** The history or the retention changed. */
  readonly changed = output<void>();

  protected readonly modelUrl = this.api.modelUrl;
  protected readonly short = formatShort;
  protected readonly busy = signal(false);
  protected readonly imported = signal('');
  protected readonly importErrors = signal<string[]>([]);
  /** Channel whose history is about to be deleted. */
  protected readonly deleting = signal('');
  /** Shorter retention to confirm: it erases data at once. */
  protected readonly shorter = signal<number | null>(null);
  protected readonly yearsSaved = signal(false);
  protected readonly yearsError = signal('');

  protected name(code: string): string {
    return this.channels().get(code) ?? code;
  }

  protected async send(field: HTMLInputElement): Promise<void> {
    const file = field.files?.[0];
    this.imported.set('');
    if (!file) {
      this.importErrors.set(['Choisissez le fichier rempli.']);
      return;
    }
    await this.act(
      async () => {
        const result = await firstValueFrom(this.api.importHistory(file));
        this.imported.set(
          `${result.added} séjour(s) ajouté(s), ${result.updated} déjà connu(s) mis à jour.`,
        );
        field.value = '';
      },
      (errors) => this.importErrors.set(errors),
    );
  }

  protected async remove(): Promise<void> {
    const channel = this.deleting();
    this.deleting.set('');
    this.imported.set('');
    await this.act(
      () => firstValueFrom(this.api.deleteHistory(channel)),
      (errors) => this.importErrors.set(errors),
    );
  }

  protected shorterText(): string {
    return (
      `Les coordonnées des voyageurs partis depuis plus de ${this.shorter()} an(s) seront ` +
      "effacées dans l'heure, sans retour possible."
    );
  }

  protected async askYears(text: string): Promise<void> {
    this.yearsSaved.set(false);
    const years = Number(text);
    if (!/^\d{1,2}$/.test(text.trim()) || years < 1 || years > 10) {
      this.yearsError.set("Un nombre entier d'années, de 1 à 10.");
    } else if (years < this.kept().retention_years) {
      this.shorter.set(years);
    } else {
      await this.saveYears(years);
    }
  }

  protected async saveYears(years: number): Promise<void> {
    this.shorter.set(null);
    await this.act(
      async () => {
        await firstValueFrom(this.api.saveRetention(years));
        this.yearsSaved.set(true);
      },
      (errors) => this.yearsError.set(errors.join(' ')),
    );
  }

  /** Runs a change; `show` gets its errors, none when it succeeded. */
  private async act(change: () => Promise<unknown>, show: (errors: string[]) => void) {
    this.busy.set(true);
    try {
      await change();
      show([]);
      this.changed.emit();
    } catch (error) {
      show(statisticsErrors(error));
    } finally {
      this.busy.set(false);
    }
  }
}
