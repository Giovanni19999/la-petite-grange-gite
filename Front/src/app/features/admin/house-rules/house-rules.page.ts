import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { Choice, ChoiceGroup } from '../../../shared/choice/choice-group';
import { AdminPagesApi } from '../pages/data-access/admin-pages.api';
import { AdminPageSummary, ApiErrorBody } from '../pages/data-access/admin-pages.models';
import {
  formatEuros,
  formatPercent,
  parseEuros,
  parsePercent,
} from '../prices/data-access/price-math';
import { HouseRules, HouseRulesApi, RuleChangeEntry } from './data-access/house-rules.api';
import { PaymentInfoSection } from './ui/payment-info-section';

/** The form as typed (text, so that "1,70" can be typed). */
interface RulesDraft {
  capacity: string;
  minDelay: string;
  arrivals: number[];
  departures: number[];
  depositMode: 'percentage' | 'fixed';
  depositPercent: string;
  depositAmount: string;
  balanceDays: string;
  taxPerNight: string;
  taxAdditional: string;
  exemptUnder: string;
  horizonMonths: string;
  horizonUntil: string;
  arrivalFrom: number;
  departureBefore: number;
  pets: boolean;
  alertDays: string;
  reminderDays: string;
  reminderInterval: string;
  freeDays: string;
  earlyPercent: string;
  latePercent: string;
  offlineDeposit: boolean;
  holdMinutes: string;
  lastMinuteTransfer: boolean;
  transferDays: string;
  /** Id of the rental terms page, '' for none. */
  termsPage: string;
}

/** Times of day by half hours, in minutes after midnight. */
const TIMES: readonly number[] = Array.from({ length: 48 }, (_, index) => index * 30);

/** Minutes after midnight → "16:00". */
export function clockTime(minutes: number): string {
  return `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
}

const WEEKDAYS: readonly { number: number; short: string; name: string }[] = [
  { number: 1, short: 'Lun', name: 'lundi' },
  { number: 2, short: 'Mar', name: 'mardi' },
  { number: 3, short: 'Mer', name: 'mercredi' },
  { number: 4, short: 'Jeu', name: 'jeudi' },
  { number: 5, short: 'Ven', name: 'vendredi' },
  { number: 6, short: 'Sam', name: 'samedi' },
  { number: 7, short: 'Dim', name: 'dimanche' },
];

const DEPOSIT_MODES: readonly Choice<'percentage' | 'fixed'>[] = [
  { value: 'percentage', label: 'Pourcentage' },
  { value: 'fixed', label: 'Montant fixe' },
];

function draftOf(rules: HouseRules): RulesDraft {
  return {
    capacity: String(rules.capacity),
    minDelay: String(rules.min_delay_days),
    arrivals: [...rules.arrival_weekdays],
    departures: [...rules.departure_weekdays],
    depositMode: rules.deposit.mode,
    depositPercent: rules.deposit.mode === 'percentage' ? String(rules.deposit.percent) : '50',
    depositAmount: rules.deposit.mode === 'fixed' ? formatEuros(rules.deposit.amount) : '',
    balanceDays: String(rules.balance_days),
    taxPerNight: formatEuros(rules.tourist_tax.per_adult_night),
    taxAdditional: formatPercent(rules.tourist_tax.additional_bp),
    exemptUnder: String(rules.tourist_tax.exempt_under),
    horizonMonths: String(rules.horizon.months),
    horizonUntil: rules.horizon.until ?? '',
    arrivalFrom: rules.arrival_from,
    departureBefore: rules.departure_before,
    pets: rules.pets_allowed,
    alertDays: String(rules.deposit_alert_days),
    reminderDays: String(rules.balance_reminder_days),
    reminderInterval: String(rules.balance_reminder_interval),
    freeDays: String(rules.free_cancellation_days),
    earlyPercent: String(rules.early_refund_percent),
    latePercent: String(rules.late_refund_percent),
    offlineDeposit: rules.offline_deposit,
    holdMinutes: String(rules.payment_hold_minutes),
    lastMinuteTransfer: rules.last_minute_transfer,
    transferDays: String(rules.transfer_days),
    termsPage: rules.terms_page === null ? '' : String(rules.terms_page),
  };
}

/** Whole number from a field, `null` if it is not one. */
function whole(text: string): number | null {
  return /^\d+$/.test(text.trim()) ? Number(text.trim()) : null;
}

/** "Règles du gîte" (F004, F007): the rules the quote and the bookings depend on, with their
 * history, and how to pay. */
@Component({
  selector: 'app-house-rules-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [DatePipe, RouterLink, HlmButtonImports, ChoiceGroup, PaymentInfoSection],
  template: `
    <section class="mx-auto flex max-w-3xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Règles du gîte</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Elles s'appliquent aux devis et réservations du site. Les nuits minimum et le ménage se
          règlent dans <a routerLink="/admin/tarifs" class="underline">Tarifs</a>.
        </p>
      </div>

      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger les règles.</p>
      }

      @if (draft(); as d) {
        <form class="flex flex-col gap-6" (submit)="$event.preventDefault(); save()">
          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Séjour</legend>
            <label class="flex flex-col gap-1 text-sm">
              Capacité (adultes et enfants)
              <input
                #capacity
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="capacity"
                [value]="d.capacity"
                (input)="patch({ capacity: capacity.value })"
              />
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Délai minimum avant l'arrivée (jours, 1 = arrivée demain au plus tôt)
              <input
                #minDelay
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="minDelay"
                [value]="d.minDelay"
                (input)="patch({ minDelay: minDelay.value })"
              />
            </label>
            @for (kind of weekdayKinds; track kind.key) {
              <fieldset class="flex flex-col gap-1 text-sm" [attr.data-weekdays]="kind.key">
                <legend class="mb-1">{{ kind.label }}</legend>
                <div class="flex flex-wrap gap-1">
                  @for (day of weekdays; track day.number) {
                    <label
                      class="cursor-pointer rounded-md border px-2 py-1 has-checked:border-primary has-checked:bg-primary/10 has-focus-visible:ring-2 has-focus-visible:ring-ring"
                      [title]="day.name"
                    >
                      <input
                        class="sr-only"
                        type="checkbox"
                        [checked]="d[kind.key].includes(day.number)"
                        [attr.aria-label]="kind.label + ' : ' + day.name"
                        (change)="toggle(kind.key, day.number)"
                      />
                      {{ day.short }}
                    </label>
                  }
                </div>
              </fieldset>
            }
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Arrivée et départ</legend>
            <div class="flex flex-wrap gap-6">
              <label class="flex flex-col gap-1 text-sm">
                Arrivée à partir de
                <select
                  #arrivalFrom
                  class="h-9 w-28 rounded-md border border-input px-2"
                  name="arrivalFrom"
                  (change)="patch({ arrivalFrom: +arrivalFrom.value })"
                >
                  @for (time of times; track time) {
                    <option [value]="time" [selected]="time === d.arrivalFrom">
                      {{ clock(time) }}
                    </option>
                  }
                </select>
              </label>
              <label class="flex flex-col gap-1 text-sm">
                Départ avant
                <select
                  #departureBefore
                  class="h-9 w-28 rounded-md border border-input px-2"
                  name="departureBefore"
                  (change)="patch({ departureBefore: +departureBefore.value })"
                >
                  @for (time of times; track time) {
                    <option [value]="time" [selected]="time === d.departureBefore">
                      {{ clock(time) }}
                    </option>
                  }
                </select>
              </label>
            </div>
            <label class="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                name="pets"
                [checked]="d.pets"
                (change)="patch({ pets: !d.pets })"
              />
              Animaux acceptés
            </label>
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Paiement</legend>
            <app-choice-group
              legend="Acompte à la réservation"
              [choices]="depositModes"
              [value]="d.depositMode"
              (changed)="patch({ depositMode: $event })"
            />
            @if (d.depositMode === 'percentage') {
              <label class="flex items-center gap-2 text-sm">
                <input
                  #percent
                  class="h-9 w-20 rounded-md border border-input px-2 text-right"
                  inputmode="numeric"
                  name="depositPercent"
                  aria-label="Acompte en pourcentage du séjour"
                  [value]="d.depositPercent"
                  (input)="patch({ depositPercent: percent.value })"
                />
                % du séjour (nuits et ménage)
              </label>
            } @else {
              <label class="flex items-center gap-2 text-sm">
                <input
                  #amount
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="decimal"
                  name="depositAmount"
                  aria-label="Montant de l'acompte"
                  [value]="d.depositAmount"
                  (input)="patch({ depositAmount: amount.value })"
                />
                € (au plus le prix du séjour)
              </label>
            }
            <label class="flex flex-col gap-1 text-sm">
              Solde dû (jours avant l'arrivée)
              <input
                #balance
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="balanceDays"
                [value]="d.balanceDays"
                (input)="patch({ balanceDays: balance.value })"
              />
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Vous alerter si l'acompte n'est pas reçu après (jours)
              <input
                #alertDays
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="alertDays"
                [value]="d.alertDays"
                (input)="patch({ alertDays: alertDays.value })"
              />
            </label>
            <div class="flex flex-wrap gap-6">
              <label class="flex flex-col gap-1 text-sm">
                Premier rappel de solde au voyageur (jours avant l'échéance, 0 = aucun)
                <input
                  #reminderDays
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="numeric"
                  name="reminderDays"
                  [value]="d.reminderDays"
                  (input)="patch({ reminderDays: reminderDays.value })"
                />
              </label>
              <label class="flex flex-col gap-1 text-sm">
                Puis un rappel tous les (jours)
                <input
                  #reminderInterval
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="numeric"
                  name="reminderInterval"
                  [value]="d.reminderInterval"
                  (input)="patch({ reminderInterval: reminderInterval.value })"
                />
              </label>
            </div>
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Paiement par carte</legend>
            <p class="text-sm text-muted-foreground">
              Réglages utilisés seulement quand le paiement en ligne est branché.
            </p>
            <label class="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                name="offlineDeposit"
                [checked]="d.offlineDeposit"
                (change)="patch({ offlineDeposit: !d.offlineDeposit })"
              />
              Accepter aussi le paiement hors ligne (virement, chèque…)
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Dates gardées pendant le paiement (minutes, 30 au moins)
              <input
                #holdMinutes
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="holdMinutes"
                [value]="d.holdMinutes"
                (input)="patch({ holdMinutes: holdMinutes.value })"
              />
            </label>
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Réservation de dernière minute</legend>
            <p class="text-sm text-muted-foreground">
              Quand l'échéance du solde est déjà passée le jour de la réservation, tout le séjour se
              paie en une fois.
            </p>
            <label class="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                name="lastMinuteTransfer"
                [checked]="d.lastMinuteTransfer"
                (change)="patch({ lastMinuteTransfer: !d.lastMinuteTransfer })"
              />
              Virement pour les réservations de dernière minute
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Délai pour recevoir ce virement (jours ; proposé si l'arrivée est plus tard)
              <input
                #transferDays
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="transferDays"
                [value]="d.transferDays"
                (input)="patch({ transferDays: transferDays.value })"
              />
            </label>
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Annulation par le voyageur</legend>
            <p class="text-sm text-muted-foreground">
              Ces conditions sont copiées sur chaque réservation et montrées au voyageur avant qu'il
              réserve. Si vous annulez vous-mêmes, tout ce qui a été reçu est remboursé.
            </p>
            <div class="flex flex-wrap gap-6">
              <label class="flex flex-col gap-1 text-sm">
                Annulation gratuite jusqu'à (jours avant l'arrivée)
                <input
                  #freeDays
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="numeric"
                  name="freeDays"
                  [value]="d.freeDays"
                  (input)="patch({ freeDays: freeDays.value })"
                />
              </label>
              <label class="flex flex-col gap-1 text-sm">
                Remboursé jusque-là (% de ce qui a été payé)
                <input
                  #earlyPercent
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="numeric"
                  name="earlyPercent"
                  [value]="d.earlyPercent"
                  (input)="patch({ earlyPercent: earlyPercent.value })"
                />
              </label>
              <label class="flex flex-col gap-1 text-sm">
                Remboursé après (%)
                <input
                  #latePercent
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="numeric"
                  name="latePercent"
                  [value]="d.latePercent"
                  (input)="patch({ latePercent: latePercent.value })"
                />
              </label>
            </div>
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Taxe de séjour (payée sur place)</legend>
            <label class="flex flex-col gap-1 text-sm">
              Par adulte et par nuit (tarif voté par la commune)
              <span class="flex items-center gap-1">
                <input
                  #tax
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="decimal"
                  name="taxPerNight"
                  [value]="d.taxPerNight"
                  (input)="patch({ taxPerNight: tax.value })"
                />
                €
              </span>
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Taxe additionnelle (départementale)
              <span class="flex items-center gap-1">
                <input
                  #additional
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  inputmode="decimal"
                  name="taxAdditional"
                  [value]="d.taxAdditional"
                  (input)="patch({ taxAdditional: additional.value })"
                />
                %
              </span>
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Exonérés en dessous de (âge)
              <input
                #exempt
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="exemptUnder"
                [value]="d.exemptUnder"
                (input)="patch({ exemptUnder: exempt.value })"
              />
            </label>
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Conditions de location</legend>
            <label class="flex flex-col gap-1 text-sm">
              Page du site qui contient les conditions (le voyageur doit les accepter)
              <select
                #terms
                class="h-9 max-w-sm rounded-md border border-input px-2"
                name="termsPage"
                (change)="patch({ termsPage: terms.value })"
              >
                <option value="" [selected]="d.termsPage === ''">
                  Aucune : la réservation en ligne est fermée
                </option>
                @for (page of pages(); track page.id) {
                  <option [value]="page.id" [selected]="String(page.id) === d.termsPage">
                    {{ page.title }}{{ page.published_at ? '' : ' (non publiée)' }}
                  </option>
                }
              </select>
            </label>
            @if (d.termsPage === '') {
              <p class="text-sm text-amber-900" data-testid="booking-closed">
                Tant qu'aucune page n'est choisie, les visiteurs ne peuvent pas réserver en ligne.
              </p>
            }
          </fieldset>

          <fieldset class="flex flex-col gap-3 rounded-lg border p-4">
            <legend class="px-1 font-semibold">Réservable à l'avance</legend>
            <label class="flex flex-col gap-1 text-sm">
              Nombre de mois
              <input
                #months
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                inputmode="numeric"
                name="horizonMonths"
                [value]="d.horizonMonths"
                (input)="patch({ horizonMonths: months.value })"
              />
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Et au plus tard le (facultatif)
              <input
                #until
                class="h-9 w-44 rounded-md border border-input px-2"
                type="date"
                name="horizonUntil"
                [value]="d.horizonUntil"
                (input)="patch({ horizonUntil: until.value })"
              />
            </label>
          </fieldset>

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
              <span class="text-sm text-muted-foreground" role="status">Règles enregistrées.</span>
            }
          </div>
        </form>

        <details class="rounded-lg border p-3" (toggle)="loadHistory()">
          <summary class="cursor-pointer font-semibold">Historique des modifications</summary>
          <ul class="mt-2 flex flex-col gap-1 text-sm" aria-label="Historique des règles">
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

      <app-payment-info-section />
    </section>
  `,
})
export class HouseRulesPage {
  private readonly api = inject(HouseRulesApi);
  private readonly pagesApi = inject(AdminPagesApi);

  protected readonly times = TIMES;
  protected readonly clock = clockTime;
  protected readonly String = String;
  protected readonly pages = signal<AdminPageSummary[]>([]);

  protected readonly weekdays = WEEKDAYS;
  protected readonly depositModes = DEPOSIT_MODES;
  protected readonly weekdayKinds = [
    { key: 'arrivals', label: "Jours d'arrivée" },
    { key: 'departures', label: 'Jours de départ' },
  ] as const;

  private readonly saved$ = signal<HouseRules | null>(null);
  protected readonly draft = signal<RulesDraft | null>(null);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly saved = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly history = signal<RuleChangeEntry[]>([]);

  protected readonly dirty = computed(() => {
    const saved = this.saved$();
    const draft = this.draft();
    return (
      saved !== null && draft !== null && JSON.stringify(draftOf(saved)) !== JSON.stringify(draft)
    );
  });

  constructor() {
    void this.load();
    void this.loadPages();
  }

  private async loadPages(): Promise<void> {
    try {
      this.pages.set(await firstValueFrom(this.pagesApi.list()));
    } catch {
      this.pages.set([]);
    }
  }

  protected patch(changes: Partial<RulesDraft>): void {
    this.draft.update((draft) => (draft ? { ...draft, ...changes } : draft));
    this.saved.set(false);
  }

  protected toggle(key: 'arrivals' | 'departures', day: number): void {
    const days = this.draft()?.[key] ?? [];
    const next = days.includes(day) ? days.filter((d) => d !== day) : [...days, day];
    this.patch({ [key]: next.sort((a, b) => a - b) });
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
    const { rules, errors } = rulesFrom(draft);
    this.errors.set(errors);
    if (!rules) {
      return;
    }
    this.busy.set(true);
    try {
      await firstValueFrom(this.api.save(rules));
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
      const rules = await firstValueFrom(this.api.rules());
      this.saved$.set(rules);
      this.draft.set(draftOf(rules));
      this.loadError.set(false);
    } catch {
      this.loadError.set(true);
    }
  }
}

/** The form → the rules, or the problems to fix (the API checks the bounds again). */
export function rulesFrom(draft: RulesDraft): { rules: HouseRules | null; errors: string[] } {
  const errors: string[] = [];
  const need = <T>(value: T | null, message: string): T => {
    if (value === null) {
      errors.push(message);
    }
    return value as T;
  };
  const capacity = need(whole(draft.capacity), 'Capacité : un nombre entier de personnes.');
  const minDelay = need(whole(draft.minDelay), 'Délai minimum : un nombre entier de jours.');
  if (draft.arrivals.length === 0) {
    errors.push("Choisissez au moins un jour d'arrivée.");
  }
  if (draft.departures.length === 0) {
    errors.push('Choisissez au moins un jour de départ.');
  }
  const percent =
    draft.depositMode === 'percentage'
      ? need(whole(draft.depositPercent), 'Acompte : un pourcentage entier.')
      : 0;
  const amount =
    draft.depositMode === 'fixed'
      ? need(parseEuros(draft.depositAmount), 'Acompte : un montant en euros.')
      : 0;
  const balanceDays = need(whole(draft.balanceDays), 'Solde : un nombre entier de jours.');
  const taxPerNight = need(
    parseEuros(draft.taxPerNight || '0'),
    'Taxe de séjour : un montant en euros, par exemple 1,70.',
  );
  const additional = need(
    parsePercent(draft.taxAdditional || '0'),
    'Taxe additionnelle : un pourcentage entre 0 et 100.',
  );
  const exemptUnder = need(whole(draft.exemptUnder), "Âge d'exonération : un nombre entier.");
  const months = need(whole(draft.horizonMonths), 'Réservable : un nombre entier de mois.');
  const alertDays = need(whole(draft.alertDays), "Alerte d'acompte : un nombre entier de jours.");
  const reminderDays = need(
    whole(draft.reminderDays),
    'Premier rappel de solde : un nombre entier de jours.',
  );
  const freeDays = need(whole(draft.freeDays), 'Annulation gratuite : un nombre entier de jours.');
  const earlyPercent = need(whole(draft.earlyPercent), 'Remboursement : un pourcentage entier.');
  const latePercent = need(whole(draft.latePercent), 'Remboursement : un pourcentage entier.');
  const holdMinutes = need(
    whole(draft.holdMinutes),
    'Dates gardées pendant le paiement : un nombre entier de minutes.',
  );
  const transferDays = need(
    whole(draft.transferDays),
    'Délai du virement : un nombre entier de jours.',
  );
  const reminderInterval = need(
    whole(draft.reminderInterval),
    'Rappels de solde : un nombre entier de jours.',
  );
  if (errors.length > 0) {
    return { rules: null, errors };
  }
  return {
    errors,
    rules: {
      capacity,
      min_delay_days: minDelay,
      arrival_weekdays: draft.arrivals,
      departure_weekdays: draft.departures,
      deposit:
        draft.depositMode === 'percentage'
          ? { mode: 'percentage', percent }
          : { mode: 'fixed', amount },
      balance_days: balanceDays,
      tourist_tax: {
        per_adult_night: taxPerNight,
        additional_bp: additional,
        exempt_under: exemptUnder,
      },
      horizon: { months, until: draft.horizonUntil || null },
      arrival_from: draft.arrivalFrom,
      departure_before: draft.departureBefore,
      pets_allowed: draft.pets,
      deposit_alert_days: alertDays,
      balance_reminder_days: reminderDays,
      balance_reminder_interval: reminderInterval,
      free_cancellation_days: freeDays,
      early_refund_percent: earlyPercent,
      late_refund_percent: latePercent,
      offline_deposit: draft.offlineDeposit,
      payment_hold_minutes: holdMinutes,
      last_minute_transfer: draft.lastMinuteTransfer,
      transfer_days: transferDays,
      terms_page: draft.termsPage === '' ? null : Number(draft.termsPage),
    },
  };
}

function errorMessages(error: unknown): string[] {
  const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
  const details = body?.error?.details ?? [];
  if (details.length > 0) {
    return details;
  }
  return [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'];
}
