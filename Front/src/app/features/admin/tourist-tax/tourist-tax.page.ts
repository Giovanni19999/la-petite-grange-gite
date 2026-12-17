import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { IsoDate, formatLong, formatShort, todayInParis } from '../../../shared/dates/dates';
import {
  euros,
  formatEuros,
  formatPercent,
  parseEuros,
  parsePercent,
} from '../prices/data-access/price-math';
import {
  TAX_METHODS,
  TaxRate,
  TaxScreen,
  TaxSettings,
  TaxStay,
  TaxSummary,
  TouristTaxApi,
  taxState,
} from './data-access/tourist-tax.api';
import { StayTaxForm, taxErrors } from './ui/stay-tax-form';

/** Periods proposed for the year shown: label, first and last day (MM-DD). */
const PERIODS = [
  { label: '1er trimestre', from: '01-01', to: '03-31' },
  { label: '2e trimestre', from: '04-01', to: '06-30' },
  { label: '3e trimestre', from: '07-01', to: '09-30' },
  { label: '4e trimestre', from: '10-01', to: '12-31' },
  { label: 'Année', from: '01-01', to: '12-31' },
] as const;

type Section = 'rates' | 'settings' | 'classification';

/**
 * "Taxe de séjour" (F011, ADR-0025): the stays of a period with their tax and the town-hall
 * summary, the dated rates, the platforms that collect the tax and the classification.
 */
@Component({
  selector: 'app-tourist-tax-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports, StayTaxForm],
  template: `
    <section class="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Taxe de séjour</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Payée par les voyageurs à leur arrivée, à part du prix du séjour. Vous la reversez ensuite
          à la commune ; les plateformes qui la collectent la reversent elles-mêmes.
        </p>
      </div>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger la taxe de séjour.</p>
      }
      @if (view(); as v) {
        @if (v.renewal_due && v.classification_ends) {
          <p
            class="rounded-lg border border-destructive p-3 text-sm"
            role="alert"
            data-testid="renewal"
          >
            Le classement du gîte
            {{ v.classification_ends < today ? 'a pris fin' : 'prend fin' }} le
            {{ long(v.classification_ends) }} : pensez à le faire renouveler. Sans classement, la
            taxe n'est plus calculée au même tarif.
          </p>
        }

        <section class="flex flex-col gap-4 rounded-lg border p-4">
          <h2 class="text-lg font-semibold">Récapitulatif pour la mairie</h2>
          <div class="flex flex-wrap items-center gap-2" role="group" aria-label="Période">
            <button
              hlmBtn
              variant="outline"
              size="sm"
              type="button"
              aria-label="Année précédente"
              (click)="changeYear(-1)"
            >
              ‹
            </button>
            <strong class="text-sm" data-testid="year">{{ year() }}</strong>
            <button
              hlmBtn
              variant="outline"
              size="sm"
              type="button"
              aria-label="Année suivante"
              (click)="changeYear(1)"
            >
              ›
            </button>
            @for (period of periods; track period.label) {
              <button
                hlmBtn
                size="sm"
                type="button"
                [variant]="isShown(period) ? 'default' : 'outline'"
                [attr.aria-pressed]="isShown(period)"
                (click)="show(year() + '-' + period.from, year() + '-' + period.to)"
              >
                {{ period.label }}
              </button>
            }
          </div>
          <form
            class="flex flex-wrap items-end gap-3 text-sm"
            aria-label="Période au choix"
            (submit)="$event.preventDefault(); show(fromField.value, toField.value)"
          >
            <label class="flex flex-col gap-1">
              Arrivées du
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
            <a hlmBtn variant="outline" size="sm" [href]="exportUrl()" download>
              Télécharger (CSV pour Excel)
            </a>
          </form>
          @if (summaryErrors().length > 0) {
            <ul class="list-inside list-disc text-sm text-destructive" role="alert">
              @for (error of summaryErrors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
          @if (summary(); as s) {
            <dl class="grid grid-cols-2 gap-3 text-sm sm:grid-cols-4" data-testid="totals">
              <div class="rounded-md border p-3">
                <dt class="text-muted-foreground">Reçue, à reverser</dt>
                <dd class="text-lg font-semibold" data-testid="total-received">
                  {{ money(s.totals.received) }}
                </dd>
              </div>
              <div class="rounded-md border p-3">
                <dt class="text-muted-foreground">Non reçue</dt>
                <dd class="text-lg font-semibold">{{ money(s.totals.not_received) }}</dd>
              </div>
              <div class="rounded-md border p-3">
                <dt class="text-muted-foreground">Collectée par les plateformes</dt>
                <dd class="text-lg font-semibold">{{ money(s.totals.collected) }}</dd>
              </div>
              <div class="rounded-md border p-3">
                <dt class="text-muted-foreground">Attendue</dt>
                <dd class="text-lg font-semibold">{{ money(s.totals.expected) }}</dd>
              </div>
            </dl>
            <p class="text-sm">
              {{ s.totals.stays }} séjour(s), {{ s.totals.nights }} nuit(s),
              {{ s.totals.taxed_nights }} nuitée(s) taxée(s).
            </p>
            @if (s.totals.to_complete > 0) {
              <p class="rounded-md border border-amber-500 p-3 text-sm" data-testid="to-complete">
                {{ s.totals.to_complete }} séjour(s) de plateforme à compléter : leur calendrier ne
                donne que les dates, indiquez le nombre d'adultes.
              </p>
            }
            <ul class="flex flex-col divide-y rounded-md border text-sm" data-testid="stays">
              @for (stay of s.stays; track key(stay)) {
                <li class="flex flex-col gap-3 p-3" [attr.data-stay]="key(stay)">
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <p class="font-medium">
                        {{ short(stay.arrival) }} → {{ short(stay.departure) }} ·
                        @if (stay.origin === 'direct') {
                          <a class="underline" [routerLink]="['/admin/reservations', stay.id]">{{
                            stay.reference
                          }}</a>
                        } @else {
                          {{ stay.platform }}
                        }
                      </p>
                      <p class="text-muted-foreground">
                        {{ stay.nights }} nuit(s)
                        @if (stay.guests && !stay.no_stay) {
                          · {{ stay.guests.adults }} adulte(s)
                          @if (stay.guests.exempt_adults > 0) {
                            dont {{ stay.guests.exempt_adults }} exonéré(s)
                          }
                          · {{ stay.guests.children }} enfant(s) · {{ money(stay.due) }}
                        }
                        ·
                        <span
                          data-testid="state"
                          class="font-medium"
                          [class.text-destructive]="stay.state === 'not_received'"
                          [class.text-amber-800]="stay.state === 'to_complete'"
                          >{{ state(stay) }}</span
                        >
                        @if (stay.receipt && stay.missing > 0) {
                          (il manque {{ money(stay.missing) }})
                        }
                      </p>
                    </div>
                    <button
                      hlmBtn
                      variant="outline"
                      size="sm"
                      type="button"
                      [attr.aria-expanded]="opened() === key(stay)"
                      (click)="toggle(stay)"
                    >
                      {{
                        opened() === key(stay)
                          ? 'Fermer'
                          : stay.state === 'to_complete'
                            ? 'Compléter'
                            : 'Modifier'
                      }}
                    </button>
                  </div>
                  @if (opened() === key(stay)) {
                    <app-stay-tax-form [stay]="stay" (saved)="staySaved()" />
                  }
                </li>
              } @empty {
                <li class="p-3 text-muted-foreground">Aucune arrivée sur cette période.</li>
              }
            </ul>
          }
        </section>

        <section class="flex flex-col gap-3 rounded-lg border p-4" data-testid="rates">
          <h2 class="text-lg font-semibold">Tarifs votés par la commune</h2>
          <p class="text-sm text-muted-foreground">
            Chaque nuit est taxée au tarif en vigueur cette nuit-là, même si le séjour a été réservé
            avant. Un nouveau tarif s'applique en général au 1er janvier : vérifiez-le auprès de la
            mairie ou sur taxesejour.impots.gouv.fr.
          </p>
          <ul class="text-sm">
            @for (rate of v.rates; track rate.valid_from) {
              <li class="flex flex-wrap items-center gap-2 py-1" [attr.data-rate]="rate.valid_from">
                <span>
                  À partir du {{ long(rate.valid_from) }} : {{ money(rate.per_adult_night) }} +
                  {{ percent(rate.additional_bp) }} % =
                  <strong>{{ money(rate.per_night) }}</strong> par adulte et par nuit
                </span>
                <button hlmBtn variant="ghost" size="sm" type="button" (click)="edit(rate)">
                  Modifier
                </button>
                <button hlmBtn variant="ghost" size="sm" type="button" (click)="removeRate(rate)">
                  Supprimer
                </button>
              </li>
            } @empty {
              <li class="text-muted-foreground">
                Aucun tarif : la taxe de séjour n'est pas demandée.
              </li>
            }
          </ul>
          <form
            class="flex flex-wrap items-end gap-3 text-sm"
            aria-label="Tarif de la taxe"
            (submit)="
              $event.preventDefault(); saveRate(start.value, rateField.value, additional.value)
            "
          >
            <label class="flex flex-col gap-1">
              À partir du
              <input
                #start
                class="h-9 rounded-md border border-input px-2"
                type="date"
                name="validFrom"
                [value]="rateDraft().from"
              />
            </label>
            <label class="flex flex-col gap-1">
              Par adulte et par nuit (€)
              <input
                #rateField
                class="h-9 w-28 rounded-md border border-input px-2 text-right"
                name="rate"
                inputmode="decimal"
                [value]="rateDraft().rate"
              />
            </label>
            <label class="flex flex-col gap-1">
              Taxe additionnelle (%)
              <input
                #additional
                class="h-9 w-28 rounded-md border border-input px-2 text-right"
                name="additional"
                inputmode="decimal"
                [value]="rateDraft().additional"
              />
            </label>
            <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
          </form>
          @if (saved() === 'rates') {
            <p class="text-sm text-muted-foreground" role="status">
              Tarifs enregistrés, réservations recalculées.
            </p>
          }
          @if (failed() === 'rates') {
            <ul class="list-inside list-disc text-sm text-destructive" role="alert">
              @for (error of errors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
        </section>

        <form
          class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
          aria-label="Collecte de la taxe"
          (submit)="$event.preventDefault(); saveCollection(v, exemptAge.value)"
        >
          <h2 class="text-lg font-semibold">Collecte</h2>
          <label class="flex flex-col gap-1">
            Exonérés en dessous de (âge)
            <input
              #exemptAge
              class="h-9 w-24 rounded-md border border-input px-2 text-right"
              name="exemptUnder"
              inputmode="numeric"
              [value]="v.settings.exempt_under"
            />
          </label>
          <fieldset class="flex flex-wrap gap-4">
            <legend class="mb-1">Moyens acceptés à l'arrivée (affichés aux voyageurs)</legend>
            @for (method of methods; track method.code) {
              <label class="flex items-center gap-2">
                <input
                  type="checkbox"
                  [name]="'method-' + method.code"
                  [checked]="accepted().has(method.code)"
                  (change)="accepted.set(toggled(accepted(), method.code))"
                />
                {{ method.label }}
              </label>
            }
          </fieldset>
          <fieldset class="flex flex-wrap gap-4">
            <legend class="mb-1">
              Plateformes qui collectent la taxe elles-mêmes (à vérifier pour votre commune)
            </legend>
            @for (platform of v.platforms; track platform.code) {
              <label class="flex items-center gap-2">
                <input
                  type="checkbox"
                  [name]="'collects-' + platform.code"
                  [checked]="collecting().has(platform.code)"
                  (change)="collecting.set(toggled(collecting(), platform.code))"
                />
                {{ platform.name }}
              </label>
            }
          </fieldset>
          <div class="flex items-center gap-3">
            <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
            @if (saved() === 'settings') {
              <span class="text-muted-foreground" role="status">Réglages enregistrés.</span>
            }
          </div>
          @if (failed() === 'settings') {
            <ul class="list-inside list-disc text-destructive" role="alert">
              @for (error of errors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
        </form>

        <form
          class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
          aria-label="Classement du gîte"
          (submit)="
            $event.preventDefault();
            saveClassification(v, stars.value, decided.value, number.value, alertDays.value)
          "
        >
          <h2 class="text-lg font-semibold">Classement du gîte</h2>
          <div class="flex flex-wrap items-end gap-3">
            <label class="flex flex-col gap-1">
              Étoiles
              <select #stars class="h-9 rounded-md border border-input px-2" name="stars">
                <option value="" [selected]="v.settings.classification_stars === null">
                  Non renseigné
                </option>
                @for (count of [1, 2, 3, 4, 5]; track count) {
                  <option [value]="count" [selected]="v.settings.classification_stars === count">
                    {{ count }}
                  </option>
                }
              </select>
            </label>
            <label class="flex flex-col gap-1">
              Date de la décision
              <input
                #decided
                class="h-9 rounded-md border border-input px-2"
                type="date"
                name="classifiedOn"
                [value]="v.settings.classified_on ?? ''"
              />
            </label>
            <label class="flex flex-col gap-1">
              M'alerter avant la fin (jours)
              <input
                #alertDays
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                name="alertDays"
                inputmode="numeric"
                [value]="v.settings.renewal_alert_days"
              />
            </label>
            <label class="flex flex-col gap-1">
              Numéro d'enregistrement (si la commune en donne un)
              <input
                #number
                class="h-9 w-64 rounded-md border border-input px-2"
                name="registration"
                [value]="v.settings.registration_number"
              />
            </label>
          </div>
          <p class="text-muted-foreground">
            @if (v.classification_ends) {
              Valable 5 ans, jusqu'au {{ long(v.classification_ends) }}.
            }
            Indiquez aussi le numéro d'enregistrement dans la page des mentions légales du site.
          </p>
          <div class="flex items-center gap-3">
            <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
            @if (saved() === 'classification') {
              <span class="text-muted-foreground" role="status">Classement enregistré.</span>
            }
          </div>
          @if (failed() === 'classification') {
            <ul class="list-inside list-disc text-destructive" role="alert">
              @for (error of errors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
        </form>
      }
    </section>
  `,
})
export class TouristTaxPage {
  private readonly api = inject(TouristTaxApi);

  protected readonly today = todayInParis();
  protected readonly periods = PERIODS;
  protected readonly methods = TAX_METHODS;
  protected readonly money = euros;
  protected readonly percent = formatPercent;
  protected readonly short = formatShort;
  protected readonly state = taxState;

  protected readonly view = signal<TaxScreen | null>(null);
  protected readonly loadError = signal(false);
  protected readonly from = signal<IsoDate>(`${this.today.slice(0, 4)}-01-01`);
  protected readonly to = signal<IsoDate>(`${this.today.slice(0, 4)}-12-31`);
  protected readonly year = signal(Number(this.today.slice(0, 4)));
  protected readonly summary = signal<TaxSummary | null>(null);
  protected readonly summaryErrors = signal<string[]>([]);
  protected readonly exportUrl = computed(() => this.api.exportUrl(this.from(), this.to()));
  /** Stay whose form is open. */
  protected readonly opened = signal('');
  protected readonly rateDraft = signal({ from: '', rate: '', additional: '' });
  protected readonly accepted = signal<ReadonlySet<string>>(new Set());
  protected readonly collecting = signal<ReadonlySet<string>>(new Set());
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly saved = signal<Section | ''>('');
  protected readonly failed = signal<Section | ''>('');

  constructor() {
    void this.load();
    void this.loadSummary();
  }

  protected long(date: IsoDate): string {
    return formatLong(date, { weekday: false });
  }

  protected key(stay: TaxStay): string {
    return `${stay.origin}-${stay.id}`;
  }

  protected toggle(stay: TaxStay): void {
    this.opened.update((open) => (open === this.key(stay) ? '' : this.key(stay)));
  }

  protected toggled(codes: ReadonlySet<string>, code: string): ReadonlySet<string> {
    const next = new Set(codes);
    if (!next.delete(code)) {
      next.add(code);
    }
    return next;
  }

  protected isShown(period: (typeof PERIODS)[number]): boolean {
    return (
      this.from() === `${this.year()}-${period.from}` && this.to() === `${this.year()}-${period.to}`
    );
  }

  /** Same days of another year. */
  protected changeYear(step: number): void {
    const year = this.year() + step;
    const shown = PERIODS.find((period) => this.isShown(period)) ?? PERIODS[4];
    this.year.set(year);
    this.show(`${year}-${shown.from}`, `${year}-${shown.to}`);
  }

  protected show(from: IsoDate, to: IsoDate): void {
    if (!from || !to || from > to) {
      this.summaryErrors.set(['Période : choisissez le premier puis le dernier jour.']);
      return;
    }
    this.from.set(from);
    this.to.set(to);
    this.opened.set('');
    void this.loadSummary();
  }

  protected async staySaved(): Promise<void> {
    this.opened.set('');
    await this.loadSummary();
  }

  protected edit(rate: TaxRate): void {
    this.rateDraft.set({
      from: rate.valid_from,
      rate: formatEuros(rate.per_adult_night),
      additional: formatPercent(rate.additional_bp),
    });
  }

  protected async saveRate(from: string, rate: string, additional: string): Promise<void> {
    const cents = parseEuros(rate);
    const bp = parsePercent(additional || '0');
    this.rateDraft.set({ from, rate, additional });
    const errors = [
      ...(from ? [] : ['Choisissez le premier jour du tarif.']),
      ...(cents === null ? ['Tarif : un montant en euros, par exemple 1,70.'] : []),
      ...(bp === null ? ['Taxe additionnelle : un pourcentage entre 0 et 100.'] : []),
    ];
    if (cents === null || bp === null || errors.length > 0) {
      this.refuse('rates', errors);
      return;
    }
    if (await this.act('rates', () => firstValueFrom(this.api.saveRate(from, cents, bp)))) {
      this.rateDraft.set({ from: '', rate: '', additional: '' });
      await this.loadSummary();
    }
  }

  protected async removeRate(rate: TaxRate): Promise<void> {
    if (
      confirm(
        `Supprimer le tarif du ${this.long(rate.valid_from)} ? Les nuits concernées reprennent le tarif précédent.`,
      ) &&
      (await this.act('rates', () => firstValueFrom(this.api.deleteRate(rate.valid_from))))
    ) {
      await this.loadSummary();
    }
  }

  protected async saveCollection(view: TaxScreen, exemptUnder: string): Promise<void> {
    if (!/^\d{1,2}$/.test(exemptUnder.trim())) {
      this.refuse('settings', ["Âge d'exonération : un nombre entier."]);
      return;
    }
    const settings: TaxSettings = {
      ...view.settings,
      exempt_under: Number(exemptUnder),
      methods: TAX_METHODS.map((method) => method.code).filter((code) => this.accepted().has(code)),
    };
    if (await this.saveSettings('settings', settings, [...this.collecting()])) {
      await this.loadSummary();
    }
  }

  protected async saveClassification(
    view: TaxScreen,
    stars: string,
    classifiedOn: string,
    registration: string,
    alertDays: string,
  ): Promise<void> {
    if (!/^\d{1,3}$/.test(alertDays.trim())) {
      this.refuse('classification', ['Alerte : un nombre entier de jours.']);
      return;
    }
    await this.saveSettings(
      'classification',
      {
        ...view.settings,
        classification_stars: stars ? Number(stars) : null,
        classified_on: classifiedOn || null,
        registration_number: registration,
        renewal_alert_days: Number(alertDays),
      },
      view.platforms.filter((platform) => platform.collects).map((platform) => platform.code),
    );
  }

  private saveSettings(
    section: Section,
    settings: TaxSettings,
    collecting: string[],
  ): Promise<boolean> {
    return this.act(section, () => firstValueFrom(this.api.saveSettings(settings, collecting)));
  }

  private refuse(section: Section, errors: string[]): void {
    this.saved.set('');
    this.failed.set(section);
    this.errors.set(errors);
  }

  /** Runs a change, then reloads the screen; false if it was refused. */
  private async act(section: Section, change: () => Promise<unknown>): Promise<boolean> {
    this.busy.set(true);
    this.saved.set('');
    this.failed.set('');
    try {
      await change();
      await this.load();
      this.saved.set(section);
      return true;
    } catch (error) {
      this.refuse(section, taxErrors(error));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  private async load(): Promise<void> {
    try {
      const view = await firstValueFrom(this.api.screen());
      this.view.set(view);
      this.accepted.set(new Set(view.settings.methods));
      this.collecting.set(
        new Set(
          view.platforms.filter((platform) => platform.collects).map((platform) => platform.code),
        ),
      );
      this.loadError.set(false);
    } catch {
      this.loadError.set(true);
    }
  }

  private async loadSummary(): Promise<void> {
    const [from, to] = [this.from(), this.to()];
    try {
      const summary = await firstValueFrom(this.api.summary(from, to));
      // A slower answer of a period no longer shown is ignored.
      if (from === this.from() && to === this.to()) {
        this.summary.set(summary);
        this.summaryErrors.set([]);
      }
    } catch (error) {
      this.summaryErrors.set(taxErrors(error));
    }
  }
}
