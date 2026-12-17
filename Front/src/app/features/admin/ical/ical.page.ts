import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { formatShort } from '../../../shared/dates/dates';
import { ApiErrorBody } from '../pages/data-access/admin-pages.models';
import { IcalApi, IcalFeed, IcalScreen, ReadResult } from './data-access/ical.api';

/**
 * "Calendriers iCal" (F014, ADR-0022): the link of each platform read by the site, the secret
 * link each platform reads, the stays read and the double bookings.
 */
@Component({
  selector: 'app-ical-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [DatePipe, RouterLink, HlmButtonImports],
  template: `
    <section class="mx-auto flex max-w-4xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Calendriers iCal</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Le site lit les calendriers d'Airbnb et de Booking, et chaque plateforme lit celui du
          site. Les plateformes ne relisent le lien du site que toutes les 30 minutes à quelques
          heures : une double réservation reste possible dans cet intervalle, le site vous alerte
          alors par e-mail et SMS.
        </p>
      </div>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger les calendriers.</p>
      }
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-sm text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
      }

      @if (view(); as v) {
        <div class="flex flex-wrap items-center gap-3">
          <button hlmBtn type="button" [disabled]="busy()" (click)="syncNow()">
            Synchroniser maintenant
          </button>
          @if (results(); as r) {
            <span class="text-sm" role="status" data-testid="sync-results">
              @for (result of r; track result.platform) {
                {{ result.platform }} :
                {{ result.error ? 'échec, ' + result.error : result.stays + ' séjour(s) lu(s)' }}.
              }
              @if (r.length === 0) {
                Aucun lien de plateforme n'est renseigné.
              }
            </span>
          }
        </div>

        @for (feed of v.feeds; track feed.code) {
          <section class="flex flex-col gap-3 rounded-lg border p-4" [attr.data-feed]="feed.code">
            <h2 class="text-lg font-semibold">{{ feed.name }}</h2>
            @if (feed.linked || feed.status !== 'active') {
              <p class="rounded-md bg-muted p-3 text-sm" data-testid="managed">
                @if (feed.linked) {
                  Reliée au channel manager : ce lien n'est lu que si le service ne répond plus.
                  Gardez-le renseigné.
                }
                @if (feed.status === 'retiring') {
                  Arrêt en cours : le lien du site ferme toutes les dates.
                } @else if (feed.status === 'inactive') {
                  Plateforme arrêtée : ce lien n'est plus lu.
                }
                <a routerLink="/admin/plateformes" class="underline">Voir les plateformes</a>
              </p>
            }
            <form
              class="flex flex-col gap-2 text-sm"
              (submit)="$event.preventDefault(); saveUrl(feed, url.value)"
            >
              <label class="flex flex-col gap-1">
                Lien iCal donné par {{ feed.name }} (export de son calendrier)
                <input
                  #url
                  class="h-9 rounded-md border border-input px-2"
                  name="import"
                  type="url"
                  placeholder="https://…"
                  [value]="feed.import_url ?? ''"
                />
              </label>
              <div class="flex flex-wrap items-center gap-2">
                <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
                @if (saved() === feed.code) {
                  <span class="text-muted-foreground" role="status">Lien enregistré.</span>
                }
              </div>
            </form>
            <p class="text-sm" data-testid="state">
              @if (!feed.import_url) {
                <span class="text-muted-foreground">Pas de lien : ce calendrier n'est pas lu.</span>
              } @else if (feed.error) {
                <span class="text-destructive">
                  Dernière lecture en échec : {{ feed.error }}.
                </span>
                Dernière lecture réussie :
                {{
                  feed.last_success_at
                    ? (feed.last_success_at | date: 'dd/MM/yyyy HH:mm')
                    : 'jamais'
                }}.
              } @else if (feed.last_success_at) {
                Lu le {{ feed.last_success_at | date: 'dd/MM/yyyy HH:mm' }} :
                {{ feed.stays_read }} séjour(s).
              } @else {
                <span class="text-muted-foreground">Pas encore lu.</span>
              }
            </p>
            @if (feed.export_url) {
              <div class="flex flex-col gap-1 text-sm">
                <span
                  >Lien du site à coller dans {{ feed.name }} (« Importer un calendrier ») :</span
                >
                <div class="flex flex-wrap items-center gap-2">
                  <input
                    class="h-9 min-w-0 flex-1 rounded-md border border-input bg-muted px-2 font-mono text-xs"
                    readonly
                    [attr.aria-label]="'Lien du site pour ' + feed.name"
                    [value]="feed.export_url"
                  />
                  <button hlmBtn variant="outline" size="sm" type="button" (click)="copy(feed)">
                    {{ copied() === feed.code ? 'Copié' : 'Copier' }}
                  </button>
                  <button hlmBtn variant="ghost" size="sm" type="button" (click)="regenerate(feed)">
                    Régénérer le lien
                  </button>
                </div>
                <span class="text-xs text-muted-foreground">
                  Gardez ce lien secret. S'il a été partagé par erreur, régénérez-le puis collez le
                  nouveau dans {{ feed.name }}.
                </span>
              </div>
            }
          </section>
        }

        <section class="flex flex-col gap-2 rounded-lg border p-4">
          <h2 class="text-lg font-semibold">Séjours lus sur les plateformes</h2>
          <ul class="text-sm" data-testid="stays">
            @for (stay of v.stays; track $index) {
              <li [class.text-destructive]="stay.conflict" [class.font-semibold]="stay.conflict">
                {{ stay.platform }} : du {{ short(stay.start) }} au {{ short(stay.end) }}
                @if (stay.conflict) {
                  — conflit avec une réservation ou une fermeture du site
                }
              </li>
            } @empty {
              <li class="text-muted-foreground">Aucun séjour à venir.</li>
            }
          </ul>
        </section>

        <form
          class="flex flex-wrap items-end gap-4 rounded-lg border p-4 text-sm"
          aria-label="Réglages de lecture"
          (submit)="$event.preventDefault(); saveSettings(poll.value, alert.value)"
        >
          <label class="flex flex-col gap-1">
            Lire les calendriers toutes les (minutes)
            <input
              #poll
              class="h-9 w-24 rounded-md border border-input px-2 text-right"
              name="poll"
              inputmode="numeric"
              [value]="v.settings.poll_minutes"
            />
          </label>
          <label class="flex flex-col gap-1">
            M'alerter si un calendrier est illisible depuis (minutes)
            <input
              #alert
              class="h-9 w-24 rounded-md border border-input px-2 text-right"
              name="alert"
              inputmode="numeric"
              [value]="v.settings.alert_after_minutes"
            />
          </label>
          <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
          @if (saved() === 'settings') {
            <span class="text-muted-foreground" role="status">Réglages enregistrés.</span>
          }
        </form>
      }
    </section>
  `,
})
export class IcalPage {
  private readonly api = inject(IcalApi);

  protected readonly view = signal<IcalScreen | null>(null);
  protected readonly results = signal<ReadResult[] | null>(null);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly saved = signal('');
  protected readonly copied = signal('');
  protected readonly short = formatShort;

  constructor() {
    void this.load();
  }

  protected async saveUrl(feed: IcalFeed, url: string): Promise<void> {
    if (await this.act(() => firstValueFrom(this.api.setImportUrl(feed.code, url)))) {
      this.saved.set(feed.code);
    }
  }

  protected async saveSettings(poll: string, alert: string): Promise<void> {
    const settings = { poll_minutes: Number(poll), alert_after_minutes: Number(alert) };
    if (
      !Number.isInteger(settings.poll_minutes) ||
      !Number.isInteger(settings.alert_after_minutes)
    ) {
      this.errors.set(['Indiquez des nombres entiers de minutes.']);
      return;
    }
    if (await this.act(() => firstValueFrom(this.api.saveSettings(settings)))) {
      this.saved.set('settings');
    }
  }

  protected async regenerate(feed: IcalFeed): Promise<void> {
    if (
      confirm(
        `Régénérer le lien de ${feed.name} ? L'ancien ne marchera plus : il faudra coller le nouveau dans ${feed.name}.`,
      )
    ) {
      await this.act(() => firstValueFrom(this.api.regenerate(feed.code)));
    }
  }

  protected async syncNow(): Promise<void> {
    await this.act(async () => this.results.set(await firstValueFrom(this.api.sync())));
  }

  protected async copy(feed: IcalFeed): Promise<void> {
    if (feed.export_url) {
      await navigator.clipboard?.writeText(feed.export_url);
      this.copied.set(feed.code);
    }
  }

  /** Runs a change, then reloads; false if it was refused. */
  private async act(change: () => Promise<unknown>): Promise<boolean> {
    this.busy.set(true);
    this.errors.set([]);
    this.saved.set('');
    try {
      await change();
      await this.load();
      return true;
    } catch (error) {
      this.errors.set(messages(error));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  private async load(): Promise<void> {
    try {
      this.view.set(await firstValueFrom(this.api.screen()));
      this.loadError.set(false);
    } catch {
      this.loadError.set(true);
    }
  }
}

function messages(error: unknown): string[] {
  const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
  const details = body?.error?.details ?? [];
  if (details.length > 0) {
    return details;
  }
  return [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'];
}
