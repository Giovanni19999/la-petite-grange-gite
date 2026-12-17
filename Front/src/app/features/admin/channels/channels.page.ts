import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ConfirmDialog } from '../../../shared/confirm/confirm-dialog';
import { formatShort } from '../../../shared/dates/dates';
import { ApiErrorBody } from '../pages/data-access/admin-pages.models';
import { euros } from '../prices/data-access/price-math';
import { ChannelsApi, ManagerScreen, Platform, PlatformStay } from './data-access/channels.api';

interface Pending {
  title: string;
  description: string;
  action: string;
  destructive: boolean;
  run: () => Promise<unknown>;
  saved: string;
}

const STATUS_TEXT: Record<Platform['status'], string> = {
  active: 'En vente',
  retiring: 'Arrêt en cours',
  inactive: 'Arrêtée',
};

/**
 * "Plateformes" (F013, ADR-0026): state of the exchanges with the channel manager, platforms
 * linked to it one by one, platforms stopped without losing a stay.
 */
@Component({
  selector: 'app-channels-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [DatePipe, RouterLink, HlmButtonImports, ConfirmDialog],
  template: `
    <section class="mx-auto flex max-w-4xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Plateformes</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Un channel manager envoie vos prix, vos séjours minimum et vos fermetures à Airbnb et
          Booking, et rapporte leurs réservations. Une plateforme qui n'y est pas reliée fonctionne
          avec ses <a routerLink="/admin/calendriers" class="underline">liens iCal</a>.
        </p>
      </div>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger les plateformes.</p>
      }
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-sm text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
      }

      @if (view(); as v) {
        <section
          class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
          aria-labelledby="service-title"
          data-testid="service"
        >
          <h2 id="service-title" class="text-lg font-semibold">
            {{ v.service?.name ?? 'Aucun channel manager' }}
          </h2>
          @if (!v.service) {
            <p>
              Aucun service n'est configuré : les plateformes sont lues avec iCal, et les prix sont
              à recopier sur chacune.
            </p>
          } @else if (v.trial) {
            <p class="rounded-md bg-amber-50 p-3 text-amber-900" data-testid="trial">
              <strong>Mode essai</strong> : rien n'est envoyé ni importé. {{ v.to_send }} nuit(s)
              seraient envoyées. iCal continue comme avant.
            </p>
          } @else if (!anyLinked()) {
            <p data-testid="none-linked">
              Aucune plateforme n'est encore reliée : rien n'est envoyé ni importé. Reliez-les une
              par une ci-dessous, après les avoir connectées dans {{ v.service.name }}.
            </p>
          } @else {
            @if (v.state.error) {
              <p class="rounded-lg border border-destructive p-3" role="alert" data-testid="outage">
                Échanges en échec
                @if (v.state.failing_since) {
                  depuis le {{ v.state.failing_since | date: 'dd/MM/yyyy HH:mm' }}
                }
                : {{ v.state.error }}. Nouvel essai chaque minute ; rien n'est perdu.
                @if (v.state.fallback) {
                  En attendant, les plateformes reliées sont lues avec iCal.
                }
              </p>
            }
            <p data-testid="state">
              Dernier import :
              {{
                v.state.last_import_at
                  ? (v.state.last_import_at | date: 'dd/MM/yyyy HH:mm')
                  : 'jamais'
              }}. Dernier envoi :
              {{
                v.state.last_sent_at ? (v.state.last_sent_at | date: 'dd/MM/yyyy HH:mm') : 'jamais'
              }}.
              {{
                v.to_send === 0 ? 'Tout est à jour.' : v.to_send + ' nuit(s) en attente d’envoi.'
              }}
            </p>
            @if (v.state.other_bookings > 0) {
              <p class="rounded-md bg-amber-50 p-3 text-amber-900" data-testid="other-bookings">
                {{ v.state.other_bookings }} réservation(s) de {{ v.service.name }} ne viennent pas
                d'une plateforme reliée : fermez aussi ces dates sur le site, dans
                <a routerLink="/admin/fermetures" class="underline">Fermetures</a>.
              </p>
            }
            <div class="flex flex-wrap gap-2">
              <button hlmBtn type="button" [disabled]="busy()" (click)="sync(false)">
                Synchroniser maintenant
              </button>
              <button
                hlmBtn
                variant="outline"
                type="button"
                [disabled]="busy()"
                (click)="sync(true)"
              >
                Tout renvoyer
              </button>
              @if (saved() === 'sync') {
                <span class="self-center text-muted-foreground" role="status">Terminé.</span>
              }
            </div>
          }
          @if (v.service; as service) {
            <ul class="list-inside list-disc text-xs text-muted-foreground">
              <li>
                Le forfait ménage et les frais des plateformes se saisissent une seule fois dans
                {{ service.name }}.
              </li>
              <li>
                {{ service.name }} ne dit pas au site si Airbnb ou Booking y sont toujours connectés
                : vérifiez-le de temps en temps dans
                <a [href]="service.panel_url" target="_blank" rel="noopener" class="underline"
                  >{{ service.name }} (nouvel onglet)</a
                >.
              </li>
            </ul>
          }
        </section>

        @for (platform of v.platforms; track platform.code) {
          <section
            class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
            [attr.data-platform]="platform.code"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h2 class="text-lg font-semibold">{{ platform.name }}</h2>
              <span class="rounded bg-muted px-2 py-0.5 text-xs" data-testid="status">
                {{ statusText[platform.status] }} ·
                {{ platform.linked ? 'reliée à ' + (v.service?.name ?? '') : 'iCal' }}
              </span>
            </div>
            <p>
              {{ platform.upcoming }} séjour(s) à venir{{
                platform.last_departure
                  ? ', dernier départ le ' + short(platform.last_departure)
                  : ''
              }}
            </p>
            @if (platform.status === 'retiring') {
              <p>
                Toutes les dates y sont fermées ; les séjours déjà réservés sont honorés. L'arrêt se
                termine de lui-même après le dernier départ.
              </p>
            }
            @if (platform.unpriced_nights > 0 && v.service) {
              <p class="text-amber-900" data-testid="unpriced">
                {{ platform.unpriced_nights }} nuit(s) ouverte(s) sans prix : fermées sur
                {{ platform.name }}.
                <a routerLink="/admin/tarifs" class="underline">Compléter les tarifs</a>
              </p>
            }
            @if (v.service && !v.trial && platform.status === 'active') {
              <form
                class="flex flex-wrap items-end gap-3"
                [attr.aria-label]="'Lien de ' + platform.name"
                (submit)="$event.preventDefault(); link(platform, number.value, false)"
              >
                <label class="flex flex-col gap-1">
                  Numéro de prix dans {{ v.service.name }}
                  <input
                    #number
                    class="h-9 w-24 rounded-md border border-input px-2 text-right"
                    name="price-number"
                    inputmode="numeric"
                    [value]="platform.price_number"
                  />
                </label>
                <button hlmBtn size="sm" type="submit" [disabled]="busy()">
                  {{ platform.linked ? 'Valider' : 'Relier à ' + v.service.name }}
                </button>
                @if (platform.linked) {
                  <button
                    hlmBtn
                    size="sm"
                    variant="ghost"
                    type="button"
                    [disabled]="busy()"
                    (click)="askUnlink(platform)"
                  >
                    Revenir à iCal
                  </button>
                }
              </form>
            }
            <div class="flex flex-wrap items-center gap-2">
              @if (platform.status === 'active') {
                <button
                  hlmBtn
                  size="sm"
                  variant="outline"
                  type="button"
                  [disabled]="busy()"
                  (click)="askRetire(platform)"
                >
                  Arrêter {{ platform.name }}
                </button>
              } @else {
                <button
                  hlmBtn
                  size="sm"
                  variant="outline"
                  type="button"
                  [disabled]="busy()"
                  (click)="activate(platform)"
                >
                  Réactiver
                </button>
              }
              @if (saved() === platform.code) {
                <span class="text-muted-foreground" role="status">Enregistré.</span>
              }
            </div>
          </section>
        }

        <section class="flex flex-col gap-2 rounded-lg border p-4">
          <h2 class="text-lg font-semibold">Séjours des plateformes</h2>
          <ul class="flex flex-col gap-1 text-sm" data-testid="stays">
            @for (stay of v.stays; track $index) {
              <li [class.text-muted-foreground]="stay.cancelled">
                {{ stay.platform }} : du {{ short(stay.start) }} au {{ short(stay.end)
                }}{{ details(stay) }}
                @if (stay.cancelled) {
                  <strong>— annulé</strong>
                }
              </li>
            } @empty {
              <li class="text-muted-foreground">Aucun séjour à venir.</li>
            }
          </ul>
        </section>

        <form
          class="flex flex-wrap items-end gap-4 rounded-lg border p-4 text-sm"
          aria-label="Réglages des échanges"
          (submit)="$event.preventDefault(); saveSettings(every.value, alert.value)"
        >
          <label class="flex flex-col gap-1">
            Importer les réservations toutes les (minutes)
            <input
              #every
              class="h-9 w-24 rounded-md border border-input px-2 text-right"
              name="import"
              inputmode="numeric"
              [value]="v.settings.import_minutes"
            />
          </label>
          <label class="flex flex-col gap-1">
            M'alerter si le service ne répond plus depuis (minutes)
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

        <details class="rounded-lg border p-3">
          <summary class="cursor-pointer font-semibold">Historique</summary>
          <ul class="mt-2 flex flex-col gap-1 text-sm" aria-label="Historique des plateformes">
            @for (event of v.events; track $index) {
              <li>
                {{ event.description }}
                @if (event.author) {
                  · {{ event.author }}
                }
                ·
                <span class="text-muted-foreground">{{ event.at | date: 'dd/MM/yyyy HH:mm' }}</span>
              </li>
            } @empty {
              <li class="text-muted-foreground">Rien pour l'instant.</li>
            }
          </ul>
        </details>
      }
    </section>

    <app-confirm-dialog
      [open]="pending() !== null"
      [title]="pending()?.title ?? ''"
      [description]="pending()?.description ?? ''"
      [confirmLabel]="pending()?.action ?? 'Confirmer'"
      [destructive]="pending()?.destructive ?? false"
      (confirmed)="runPending()"
      (cancelled)="pending.set(null)"
    />
  `,
})
export class ChannelsPage {
  private readonly api = inject(ChannelsApi);

  protected readonly view = signal<ManagerScreen | null>(null);
  protected readonly anyLinked = computed(
    () => this.view()?.platforms.some((platform) => platform.linked) ?? false,
  );
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  /** What was last saved: `settings`, `sync` or the code of a platform. */
  protected readonly saved = signal('');
  protected readonly pending = signal<Pending | null>(null);
  protected readonly short = formatShort;
  protected readonly statusText = STATUS_TEXT;

  constructor() {
    void this.load();
  }

  /** Guests, amounts and booking date, when the platform gives them. */
  protected details(stay: PlatformStay): string {
    const parts: string[] = [];
    if (stay.adults !== null) {
      const children = stay.children ? `, ${stay.children} enfant(s)` : '';
      parts.push(`${stay.adults} adulte(s)${children}`);
    }
    if (stay.amount !== null) {
      parts.push(euros(stay.amount));
    }
    if (stay.commission !== null) {
      parts.push(`commission ${euros(stay.commission)}`);
    }
    if (stay.booked_on !== null) {
      parts.push(`réservé le ${formatShort(stay.booked_on)}`);
    }
    return parts.map((part) => ` · ${part}`).join('');
  }

  protected async sync(everything: boolean): Promise<void> {
    await this.act('sync', () => firstValueFrom(this.api.sync(everything)));
  }

  protected async saveSettings(every: string, alert: string): Promise<void> {
    const settings = { import_minutes: Number(every), alert_after_minutes: Number(alert) };
    if (
      !Number.isInteger(settings.import_minutes) ||
      !Number.isInteger(settings.alert_after_minutes)
    ) {
      this.errors.set(['Indiquez des nombres entiers de minutes.']);
      return;
    }
    await this.act('settings', () => firstValueFrom(this.api.saveSettings(settings)));
  }

  /** Links the platform, or asks first when the service misses some of its stays. */
  protected async link(platform: Platform, number: string, confirmed: boolean): Promise<void> {
    const priceNumber = Number(number);
    if (!Number.isInteger(priceNumber) || priceNumber < 1 || priceNumber > 16) {
      this.errors.set(['Numéro de prix : de 1 à 16.']);
      return;
    }
    await this.act(platform.code, async () => {
      const result = await firstValueFrom(this.api.link(platform.code, priceNumber, confirmed));
      if (!result.linked) {
        const service = this.view()?.service?.name ?? 'le service';
        const stays = result.unknown
          .map((stay) => `du ${formatShort(stay.start)} au ${formatShort(stay.end)}`)
          .join(' ; ');
        this.pending.set({
          title: `Relier ${platform.name} malgré tout ?`,
          description: `${service} ne connaît pas ces séjours lus avec iCal : ${stays}. S'ils sont réels, annulez et importez-les d'abord dans ${service} : leurs dates seraient rouvertes à la vente. Reliez seulement s'ils n'existent plus ou s'ils recopient des fermetures.`,
          action: 'Relier',
          destructive: true,
          saved: platform.code,
          run: () => firstValueFrom(this.api.link(platform.code, priceNumber, true)),
        });
      }
      return result.linked;
    });
  }

  protected askUnlink(platform: Platform): void {
    this.pending.set({
      title: `Ne plus relier ${platform.name} ?`,
      description: `Le site n'enverra plus rien pour ${platform.name} et relira son lien iCal. Coupez aussi sa connexion dans ${this.view()?.service?.name ?? 'le service'}, et vérifiez les deux liens iCal.`,
      action: 'Revenir à iCal',
      destructive: true,
      saved: platform.code,
      run: () => firstValueFrom(this.api.unlink(platform.code)),
    });
  }

  protected askRetire(platform: Platform): void {
    const stays =
      platform.upcoming === 0
        ? 'Aucun séjour à venir.'
        : `${platform.upcoming} séjour(s) à venir honoré(s)` +
          (platform.last_departure
            ? `, dernier départ le ${formatShort(platform.last_departure)}.`
            : '.');
    this.pending.set({
      title: `Arrêter ${platform.name} ?`,
      description: `${stays} Toutes les dates y seront fermées ; l'autre plateforme et le site ne changent pas. Ensuite, sur ${platform.name} : vérifiez que le calendrier est bien fermé, gardez l'annonce et le compte jusqu'au dernier départ et au dernier versement, puis désactivez l'annonce. Vos prix et l'historique sont conservés.`,
      action: 'Arrêter',
      destructive: true,
      saved: platform.code,
      run: () => firstValueFrom(this.api.retire(platform.code)),
    });
  }

  protected async activate(platform: Platform): Promise<void> {
    await this.act(platform.code, () => firstValueFrom(this.api.activate(platform.code)));
  }

  protected async runPending(): Promise<void> {
    const pending = this.pending();
    this.pending.set(null);
    if (pending) {
      await this.act(pending.saved, pending.run);
    }
  }

  /** Runs a change, then reloads; nothing is said to be saved when it answers `false`. */
  private async act(saved: string, change: () => Promise<unknown>): Promise<void> {
    this.busy.set(true);
    this.errors.set([]);
    this.saved.set('');
    try {
      const done = await change();
      await this.load();
      this.saved.set(done === false ? '' : saved);
    } catch (error) {
      this.errors.set(messages(error));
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
