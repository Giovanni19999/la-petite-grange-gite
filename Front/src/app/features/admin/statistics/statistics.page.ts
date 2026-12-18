import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { IsoDate, formatMonth, formatShort, todayInParis } from '../../../shared/dates/dates';
import {
  Figures,
  KeptData,
  MonthFigures,
  Report,
  SourceScore,
  StatisticsApi,
  statisticsErrors,
} from './data-access/statistics.api';
import { difference, percent, presets, tenths, wholeEuros } from './data-access/statistics-format';
import { KeptDataPanel } from './ui/kept-data';
import { MonthChart } from './ui/month-chart';

/** A figure with the one of the year before. */
interface Tile {
  key: string;
  label: string;
  value: string;
  /** Value one year before and the difference. */
  before: string | null;
  note?: string;
}

const SOURCES: Record<SourceScore['source'], string> = {
  site: 'Site',
  airbnb: 'Airbnb',
  booking: 'Booking',
  google: 'Google',
};

/**
 * "Statistiques" (F018, ADR-0027): the figures of a period computed by the API, beside those of
 * the year before; exports, history before the site and retention of the guests' data.
 */
@Component({
  selector: 'app-statistics-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports, KeptDataPanel, MonthChart],
  template: `
    <section class="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Statistiques</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Réservations du site, d'Airbnb et de Booking, comparées à la même période un an avant. Les
          montants sont hors taxe de séjour et hors dépôt de garantie.
        </p>
      </div>

      <div class="flex flex-col gap-3">
        <div class="flex flex-wrap gap-2" role="group" aria-label="Période">
          @for (preset of presets; track preset.label) {
            <button
              hlmBtn
              size="sm"
              type="button"
              [variant]="preset.from === from() && preset.to === to() ? 'default' : 'outline'"
              [attr.aria-pressed]="preset.from === from() && preset.to === to()"
              (click)="show(preset.from, preset.to)"
            >
              {{ preset.label }}
            </button>
          }
        </div>
        <form
          class="flex flex-wrap items-end gap-3 text-sm"
          aria-label="Période au choix"
          (submit)="$event.preventDefault(); show(fromField.value, toField.value)"
        >
          <label class="flex flex-col gap-1">
            Du
            <input
              #fromField
              class="h-9 rounded-md border border-input px-2"
              type="date"
              name="from"
              [value]="from()"
            />
          </label>
          <label class="flex flex-col gap-1">
            au
            <input
              #toField
              class="h-9 rounded-md border border-input px-2"
              type="date"
              name="to"
              [value]="to()"
            />
          </label>
          <button hlmBtn variant="outline" size="sm" type="submit">Afficher</button>
          <label class="flex flex-col gap-1">
            Canal
            <select
              #channelField
              class="h-9 rounded-md border border-input bg-background px-2"
              name="channel"
              (change)="choose(channelField.value)"
            >
              <option value="">Tous</option>
              @for (item of names(); track item[0]) {
                <option [value]="item[0]">{{ item[1] }}</option>
              }
            </select>
          </label>
        </form>
      </div>
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-sm text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
      }

      @if (report(); as r) {
        <div
          class="flex flex-col gap-6 transition-opacity"
          [class.opacity-60]="loading()"
          [attr.aria-busy]="loading()"
        >
          <p class="text-sm text-muted-foreground" data-testid="comparison">
            Du {{ short(r.current.from) }} au {{ short(r.current.to) }},
            @if (r.previous) {
              comparé à la période du {{ short(r.previous.from) }} au {{ short(r.previous.to) }}.
            } @else {
              sans comparaison : aucun séjour connu un an avant.
            }
            @if (r.ongoing) {
              Les nuits à venir déjà réservées sont comptées.
            }
          </p>
          @if (r.current.figures.unpriced_nights > 0) {
            <p
              class="rounded-md border border-amber-500 bg-amber-50 p-3 text-sm text-amber-900"
              data-testid="unpriced"
            >
              Montant inconnu pour {{ r.current.figures.unpriced_nights }} nuit(s), lue(s) dans un
              calendrier iCal qui ne donne que les dates : elles comptent dans le remplissage, pas
              dans les revenus.
              @if (r.current.figures.planned_gross > 0) {
                Prévu à vos prix : {{ money(r.current.figures.planned_gross) }} affichés,
                {{ money(r.current.figures.planned_net) }} touchés.
              }
              Après le séjour, vous pouvez donner son montant avec le fichier décrit plus bas.
            </p>
          }

          <dl class="grid grid-cols-2 gap-3 text-sm lg:grid-cols-4" data-testid="main">
            @for (tile of main(); track tile.key) {
              <div class="rounded-lg border p-3" [attr.data-figure]="tile.key">
                <dt class="text-muted-foreground">{{ tile.label }}</dt>
                <dd class="mt-1 text-2xl font-semibold">{{ tile.value }}</dd>
                @if (tile.before) {
                  <dd class="mt-1 text-xs text-muted-foreground" data-testid="before">
                    {{ tile.before }}
                  </dd>
                }
                @if (tile.note) {
                  <dd class="mt-1 text-xs text-muted-foreground">{{ tile.note }}</dd>
                }
              </div>
            }
          </dl>

          <div class="grid gap-4 lg:grid-cols-2">
            <app-month-chart
              heading="Taux d'occupation"
              [months]="r.current.months"
              [previous]="r.previous?.months ?? null"
              [value]="occupancy"
              [format]="rate"
              [full]="10000"
            />
            <app-month-chart
              heading="Chiffre d'affaires brut"
              [months]="r.current.months"
              [previous]="r.previous?.months ?? null"
              [value]="gross"
              [format]="money"
            />
          </div>
          <details class="rounded-lg border p-4 text-sm">
            <summary class="cursor-pointer font-semibold">Voir les chiffres par mois</summary>
            <div class="mt-3 overflow-x-auto">
              <table class="w-full text-right tabular-nums" data-testid="months">
                <thead class="text-muted-foreground">
                  <tr>
                    <th class="py-1 pr-3 text-left font-normal">Mois</th>
                    <th class="px-3 font-normal">Nuits louées</th>
                    <th class="px-3 font-normal">Occupation</th>
                    <th class="px-3 font-normal">Brut</th>
                    <th class="px-3 font-normal">Net</th>
                    @if (r.previous) {
                      <th class="px-3 font-normal">Occupation un an avant</th>
                      <th class="pl-3 font-normal">Brut un an avant</th>
                    }
                  </tr>
                </thead>
                <tbody>
                  @for (month of r.current.months; track month.from; let index = $index) {
                    <tr class="border-t">
                      <th class="py-1.5 pr-3 text-left font-normal whitespace-nowrap">
                        {{ monthName(month) }}
                      </th>
                      <td class="px-3">{{ month.figures.rented_nights }}</td>
                      <td class="px-3">{{ rate(month.figures.occupancy_bp ?? 0) }}</td>
                      <td class="px-3">{{ money(month.figures.gross) }}</td>
                      <td class="px-3">{{ money(month.figures.net) }}</td>
                      @if (r.previous?.months?.[index]; as before) {
                        <td class="px-3">{{ rate(before.figures.occupancy_bp ?? 0) }}</td>
                        <td class="pl-3">{{ money(before.figures.gross) }}</td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          </details>

          <section class="flex flex-col gap-3 rounded-lg border p-4 text-sm">
            <h2 class="text-lg font-semibold">Par canal</h2>
            <div class="overflow-x-auto">
              <table class="w-full text-right tabular-nums" data-testid="channels">
                <thead class="text-muted-foreground">
                  <tr>
                    <th class="py-1 pr-3 text-left font-normal">Canal</th>
                    <th class="px-3 font-normal">Arrivées</th>
                    <th class="px-3 font-normal">Nuits</th>
                    <th class="px-3 font-normal">Brut</th>
                    <th class="px-3 font-normal">Part du brut</th>
                    <th class="px-3 font-normal">Commission</th>
                    <th class="px-3 font-normal">Net</th>
                    <th class="px-3 font-normal">Prix moyen / nuit</th>
                    <th class="pl-3 font-normal">Annulations</th>
                  </tr>
                </thead>
                <tbody>
                  @for (channel of r.current.channels; track channel.code) {
                    <tr class="border-t whitespace-nowrap" [attr.data-channel]="channel.code">
                      <th class="py-1.5 pr-3 text-left font-medium">{{ channel.name }}</th>
                      <td class="px-3">{{ channel.figures.stays }}</td>
                      <td class="px-3">{{ channel.figures.rented_nights }}</td>
                      <td class="px-3">{{ money(channel.figures.gross) }}</td>
                      <td class="px-3">{{ share(channel.figures) }}</td>
                      <td class="px-3">{{ commission(channel.figures) }}</td>
                      <td class="px-3">{{ money(channel.figures.net) }}</td>
                      <td class="px-3">{{ averageNight(channel.figures) }}</td>
                      <td class="pl-3">{{ cancellations(channel.figures) }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            @if (estimated()) {
              <p class="text-xs text-muted-foreground">
                Estimé : la plateforme n'a pas donné sa commission, elle est calculée avec le taux
                saisi dans « Tarifs ».
              </p>
            }
          </section>

          <section class="flex flex-col gap-3">
            <h2 class="text-lg font-semibold">Séjours et voyageurs</h2>
            <p class="text-sm text-muted-foreground">Séjours dont l'arrivée est dans la période.</p>
            <dl class="grid grid-cols-2 gap-3 text-sm lg:grid-cols-4" data-testid="stays">
              @for (tile of stays(); track tile.key) {
                <div class="rounded-lg border p-3" [attr.data-figure]="tile.key">
                  <dt class="text-muted-foreground">{{ tile.label }}</dt>
                  <dd class="mt-1 text-lg font-semibold">{{ tile.value }}</dd>
                  @if (tile.before) {
                    <dd class="mt-1 text-xs text-muted-foreground" data-testid="before">
                      {{ tile.before }}
                    </dd>
                  }
                  @if (tile.note) {
                    <dd class="mt-1 text-xs text-muted-foreground">{{ tile.note }}</dd>
                  }
                </div>
              }
            </dl>
          </section>

          <div class="grid gap-4 text-sm lg:grid-cols-2">
            <section class="rounded-lg border p-4">
              <h2 class="font-semibold">Notes des voyageurs</h2>
              @for (score of r.current.reviews; track score.source) {
                <p class="mt-2" [attr.data-source]="score.source">
                  {{ source(score) }} : <strong>{{ tenths(score.average) }}/10</strong> ({{
                    score.count
                  }}
                  avis){{ scoreBefore(score) }}
                </p>
              } @empty {
                <p class="mt-2 text-muted-foreground">Aucun avis écrit dans cette période.</p>
              }
            </section>
            <section class="rounded-lg border p-4">
              <h2 class="font-semibold">Pays des voyageurs</h2>
              @for (country of r.current.countries; track country.name) {
                <p class="mt-2">{{ country.name }} : {{ country.stays }} séjour(s)</p>
              } @empty {
                <p class="mt-2 text-muted-foreground">Aucune réservation du site.</p>
              }
              <p class="mt-2 text-xs text-muted-foreground">
                Réservations du site seulement : le pays des voyageurs des plateformes n'est pas
                importé.
              </p>
            </section>
          </div>

          <div class="flex flex-wrap items-center gap-3">
            <a hlmBtn variant="outline" size="sm" [href]="exportUrl('months')" download>
              Télécharger les mois (CSV)
            </a>
            <a hlmBtn variant="outline" size="sm" [href]="exportUrl('stays')" download>
              Télécharger les séjours (CSV)
            </a>
            <span class="text-xs text-muted-foreground">
              Tous les canaux, pour Excel, sans nom de voyageur.
            </span>
          </div>
        </div>
      }

      @if (kept(); as k) {
        <app-kept-data [kept]="k" [channels]="channelNames()" (changed)="reload()" />
      }
    </section>
  `,
})
export class StatisticsPage {
  private readonly api = inject(StatisticsApi);

  protected readonly presets = presets(todayInParis());
  protected readonly money = wholeEuros;
  protected readonly rate = percent;
  protected readonly tenths = tenths;
  protected readonly short = formatShort;
  protected readonly occupancy = (month: MonthFigures) => month.figures.occupancy_bp ?? 0;
  protected readonly gross = (month: MonthFigures) => month.figures.gross;

  /** "Cette année" first. */
  protected readonly from = signal<IsoDate>(this.presets[1].from);
  protected readonly to = signal<IsoDate>(this.presets[1].to);
  protected readonly channel = signal('');
  protected readonly report = signal<Report | null>(null);
  protected readonly kept = signal<KeptData | null>(null);
  protected readonly loading = signal(false);
  protected readonly errors = signal<string[]>([]);
  /** Every channel seen so far, by code. */
  protected readonly channelNames = signal<ReadonlyMap<string, string>>(new Map());
  protected readonly names = computed(() => [...this.channelNames()]);

  protected readonly estimated = computed(
    () => this.report()?.current.channels.some((channel) => channel.figures.net_estimated) ?? false,
  );

  protected readonly main = computed<Tile[]>(() => {
    const [now, before] = this.compared();
    if (!now) {
      return [];
    }
    return [
      {
        key: 'occupancy',
        label: "Taux d'occupation",
        value: now.occupancy_bp === null ? '—' : percent(now.occupancy_bp),
        before: this.before(now.occupancy_bp, before?.occupancy_bp, percent, 'rate'),
        note: this.nightsNote(now),
      },
      {
        key: 'gross',
        label: "Chiffre d'affaires brut",
        value: wholeEuros(now.gross),
        before: this.before(now.gross, before?.gross, wholeEuros, 'amount'),
      },
      {
        key: 'net',
        label: 'Il vous reste après commission',
        value: wholeEuros(now.net),
        before: this.before(now.net, before?.net, wholeEuros, 'amount'),
        note: now.net_estimated ? 'en partie estimé' : undefined,
      },
      {
        key: 'average_night',
        label: 'Prix moyen par nuit louée',
        value: this.averageNight(now),
        before: this.before(now.average_night, before?.average_night, wholeEuros, 'amount'),
        note:
          now.per_open_night === null
            ? undefined
            : `${wholeEuros(now.per_open_night)} par nuit ouverte`,
      },
    ];
  });

  protected readonly stays = computed<Tile[]>(() => {
    const [now, before] = this.compared();
    if (!now) {
      return [];
    }
    const tile = (
      key: keyof Figures,
      label: string,
      format: (value: number) => string,
      note?: string,
    ): Tile => {
      const value = now[key] as number | null;
      const earlier = before?.[key] as number | null | undefined;
      return {
        key,
        label,
        value: value === null ? '—' : format(value),
        before: earlier === null || earlier === undefined ? null : `${format(earlier)} un an avant`,
        note,
      };
    };
    return [
      tile('stays', 'Séjours', String),
      tile('average_length', 'Durée moyenne', (value) => `${tenths(value)} nuits`),
      tile('average_guests', 'Voyageurs en moyenne', tenths),
      tile('average_lead_days', "Réservé à l'avance", (value) => `${value} jours`),
      tile('cancelled', 'Annulations', String, this.cancelledNote(now)),
      tile('abandoned', 'Paiements abandonnés', String, 'paiement par carte jamais terminé'),
      tile(
        'returning_guests',
        'Voyageurs déjà venus',
        String,
        `sur ${now.known_guests} réservation(s) du site`,
      ),
    ];
  });

  constructor() {
    void this.load();
    void this.loadKept();
  }

  protected show(from: IsoDate, to: IsoDate): void {
    if (!from || !to || from > to) {
      this.errors.set(['Période : choisissez le premier puis le dernier jour.']);
      return;
    }
    this.from.set(from);
    this.to.set(to);
    void this.load();
  }

  protected choose(channel: string): void {
    this.channel.set(channel);
    void this.load();
  }

  protected exportUrl(file: 'months' | 'stays'): string {
    return this.api.exportUrl(file, this.from(), this.to());
  }

  protected monthName(month: MonthFigures): string {
    const [year, number] = month.from.split('-').map(Number);
    return formatMonth(year, number - 1);
  }

  protected source(score: SourceScore): string {
    return SOURCES[score.source];
  }

  protected scoreBefore(score: SourceScore): string {
    const before = this.report()?.previous?.reviews.find((other) => other.source === score.source);
    return before ? `, ${tenths(before.average)}/10 un an avant` : '';
  }

  /** Part of a channel in the gross turnover of all. */
  protected share(figures: Figures): string {
    const total = (this.report()?.current.channels ?? []).reduce(
      (sum, channel) => sum + channel.figures.gross,
      0,
    );
    return total === 0 ? '—' : percent((figures.gross * 10_000) / total);
  }

  protected commission(figures: Figures): string {
    return wholeEuros(figures.gross - figures.net) + (figures.net_estimated ? ' (estimé)' : '');
  }

  protected averageNight(figures: Figures): string {
    return figures.average_night === null ? '—' : wholeEuros(figures.average_night);
  }

  protected cancellations(figures: Figures): string {
    return figures.cancellation_bp
      ? `${figures.cancelled} (${percent(figures.cancellation_bp)})`
      : String(figures.cancelled);
  }

  protected reload(): void {
    void this.load();
    void this.loadKept();
  }

  private compared(): [Figures | undefined, Figures | undefined] {
    return [this.report()?.current.figures, this.report()?.previous?.figures];
  }

  /** "+12 % (10 500 € un an avant)". */
  private before(
    now: number | null,
    before: number | null | undefined,
    format: (value: number) => string,
    kind: 'rate' | 'amount',
  ): string | null {
    if (before === null || before === undefined) {
      return null;
    }
    const change = difference(now, before, kind);
    return change === null
      ? `${format(before)} un an avant`
      : `${change} (${format(before)} un an avant)`;
  }

  private nightsNote(figures: Figures): string {
    const apart = [
      figures.private_nights > 0 ? `${figures.private_nights} privée(s)` : '',
      figures.closed_nights > 0 ? `${figures.closed_nights} fermée(s)` : '',
    ].filter(Boolean);
    return (
      `${figures.rented_nights} nuit(s) sur ${figures.open_nights} ouvertes` +
      (apart.length > 0 ? `, ${apart.join(', ')} à part` : '')
    );
  }

  private cancelledNote(figures: Figures): string | undefined {
    const notes = [
      figures.cancellation_bp ? `${percent(figures.cancellation_bp)} des réservations` : '',
      figures.kept_after_cancellation > 0
        ? `${wholeEuros(figures.kept_after_cancellation)} gardés, hors chiffre d'affaires`
        : '',
    ].filter(Boolean);
    return notes.join(', ') || undefined;
  }

  private async load(): Promise<void> {
    const [from, to, channel] = [this.from(), this.to(), this.channel()];
    // A slower answer of a choice no longer shown is ignored.
    const shown = () => from === this.from() && to === this.to() && channel === this.channel();
    this.loading.set(true);
    try {
      const report = await firstValueFrom(this.api.report(from, to, channel));
      if (shown()) {
        this.report.set(report);
        this.errors.set([]);
        const names = new Map(this.channelNames());
        report.current.channels.forEach((item) => names.set(item.code, item.name));
        this.channelNames.set(names);
      }
    } catch (error) {
      if (shown()) {
        this.errors.set(statisticsErrors(error));
      }
    } finally {
      if (shown()) {
        this.loading.set(false);
      }
    }
  }

  private async loadKept(): Promise<void> {
    try {
      this.kept.set(await firstValueFrom(this.api.kept()));
    } catch (error) {
      this.errors.set(statisticsErrors(error));
    }
  }
}
