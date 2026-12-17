import { HttpErrorResponse } from '@angular/common/http';
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  linkedSignal,
  output,
  signal,
} from '@angular/core';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { todayInParis } from '../../../../shared/dates/dates';
import { ApiErrorBody } from '../../pages/data-access/admin-pages.models';
import { euros, formatEuros, parseEuros } from '../../prices/data-access/price-math';
import {
  TAX_METHODS,
  TaxMethod,
  TaxRecord,
  TaxStay,
  TouristTaxApi,
} from '../data-access/tourist-tax.api';

interface Draft {
  adults: string;
  children: string;
  exempt: string;
  reason: string;
  noStay: boolean;
  received: boolean;
  /** Empty: the amount due for the guests typed. */
  amount: string | null;
  method: TaxMethod;
  on: string;
}

function draftOf(stay: TaxStay): Draft {
  return {
    adults: String(stay.guests?.adults ?? ''),
    children: String(stay.guests?.children ?? 0),
    exempt: String(stay.guests?.exempt_adults ?? 0),
    reason: stay.guests?.exemption_reason ?? '',
    noStay: stay.no_stay,
    received: stay.receipt !== null,
    amount: stay.receipt ? formatEuros(stay.receipt.amount) : null,
    method: stay.receipt?.method ?? 'especes',
    on: stay.receipt?.on ?? todayInParis(),
  };
}

/** A whole number from 0; `null` otherwise. */
function whole(text: string): number | null {
  return /^\d{1,3}$/.test(text.trim()) ? Number(text) : null;
}

/** Guests who came, exemptions and tax received of a stay (F011). */
@Component({
  selector: 'app-stay-tax-form',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HlmButtonImports],
  template: `
    @let d = draft();
    <form
      class="flex flex-col gap-3 text-sm"
      aria-label="Taxe de séjour du séjour"
      (submit)="$event.preventDefault(); save()"
    >
      <label class="flex items-center gap-2">
        <input
          type="checkbox"
          name="noStay"
          [checked]="d.noStay"
          (change)="patch({ noStay: !d.noStay })"
        />
        Pas de séjour (dates bloquées, voyageur jamais venu)
      </label>
      @if (!d.noStay) {
        <div class="flex flex-wrap items-end gap-3">
          <label class="flex flex-col gap-1">
            Adultes venus
            <input
              #adults
              class="h-9 w-20 rounded-md border border-input px-2 text-right"
              name="taxAdults"
              inputmode="numeric"
              [value]="d.adults"
              (input)="patch({ adults: adults.value })"
            />
          </label>
          <label class="flex flex-col gap-1">
            Enfants
            <input
              #children
              class="h-9 w-20 rounded-md border border-input px-2 text-right"
              name="taxChildren"
              inputmode="numeric"
              [value]="d.children"
              (input)="patch({ children: children.value })"
            />
          </label>
          <label class="flex flex-col gap-1">
            Adultes exonérés
            <input
              #exempt
              class="h-9 w-20 rounded-md border border-input px-2 text-right"
              name="taxExempt"
              inputmode="numeric"
              [value]="d.exempt"
              (input)="patch({ exempt: exempt.value })"
            />
          </label>
          @if (d.exempt !== '0' && d.exempt !== '') {
            <label class="flex flex-col gap-1">
              Motif de l'exonération
              <input
                #reason
                class="h-9 w-64 rounded-md border border-input px-2"
                name="taxReason"
                placeholder="travailleur saisonnier, habitant de la commune…"
                [value]="d.reason"
                (input)="patch({ reason: reason.value })"
              />
            </label>
          }
        </div>
        <p data-testid="tax-due">
          Taxe pour {{ stay().nights }} nuit(s) :
          <strong>{{ due() === null ? '—' : money(due()!) }}</strong>
          @if (stay().collected) {
            · collectée par {{ stay().platform }} : rien à demander à l'arrivée
          }
        </p>
        @if (!stay().collected || d.received) {
          <label class="flex items-center gap-2">
            <input
              type="checkbox"
              name="taxReceived"
              [checked]="d.received"
              (change)="patch({ received: !d.received })"
            />
            Taxe reçue
          </label>
        }
        @if (d.received) {
          <div class="flex flex-wrap items-end gap-3">
            <label class="flex flex-col gap-1">
              Montant reçu (€)
              <input
                #amount
                class="h-9 w-28 rounded-md border border-input px-2 text-right"
                name="taxAmount"
                inputmode="decimal"
                [value]="amountText()"
                (input)="patch({ amount: amount.value })"
              />
            </label>
            <label class="flex flex-col gap-1">
              Par
              <select
                #method
                class="h-9 rounded-md border border-input px-2"
                name="taxMethod"
                (change)="setMethod(method.value)"
              >
                @for (choice of methods; track choice.code) {
                  <option [value]="choice.code" [selected]="choice.code === d.method">
                    {{ choice.label }}
                  </option>
                }
              </select>
            </label>
            <label class="flex flex-col gap-1">
              Le
              <input
                #on
                class="h-9 rounded-md border border-input px-2"
                type="date"
                name="taxOn"
                [max]="today"
                [value]="d.on"
                (change)="patch({ on: on.value })"
              />
            </label>
          </div>
        }
      }
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
      }
      <div>
        <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
      </div>
    </form>
  `,
})
export class StayTaxForm {
  private readonly api = inject(TouristTaxApi);

  readonly stay = input.required<TaxStay>();
  readonly saved = output<void>();

  protected readonly draft = linkedSignal(() => draftOf(this.stay()));
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly methods = TAX_METHODS;
  protected readonly today = todayInParis();
  protected readonly money = euros;

  /** Preview of the tax; the API computes the amount kept. */
  protected readonly due = computed(() => {
    const adults = whole(this.draft().adults);
    const exempt = whole(this.draft().exempt || '0');
    return adults === null || exempt === null
      ? null
      : Math.max(adults - exempt, 0) * this.stay().per_adult;
  });
  protected readonly amountText = computed(
    () => this.draft().amount ?? formatEuros(this.due() ?? 0),
  );

  protected patch(change: Partial<Draft>): void {
    this.draft.update((draft) => ({ ...draft, ...change }));
  }

  protected setMethod(code: string): void {
    const method = TAX_METHODS.find((choice) => choice.code === code)?.code;
    if (method) {
      this.patch({ method });
    }
  }

  protected async save(): Promise<void> {
    const record = this.recordOf(this.draft());
    if (!record) {
      return;
    }
    this.busy.set(true);
    this.errors.set([]);
    try {
      await firstValueFrom(this.api.record(this.stay(), record));
      this.saved.emit();
    } catch (error) {
      this.errors.set(taxErrors(error));
    } finally {
      this.busy.set(false);
    }
  }

  private recordOf(draft: Draft): TaxRecord | null {
    const adults = whole(draft.adults || (draft.noStay ? '0' : ''));
    const children = whole(draft.children || '0');
    const exempt = whole(draft.exempt || '0');
    const amount = parseEuros(this.amountText());
    const received = draft.received && !draft.noStay;
    const errors: string[] = [];
    if (adults === null || children === null || exempt === null) {
      errors.push('Voyageurs : des nombres entiers.');
    }
    if (received && amount === null) {
      errors.push('Montant reçu : un montant en euros, par exemple 11,22.');
    }
    this.errors.set(errors);
    if (errors.length > 0) {
      return null;
    }
    return {
      guests: {
        adults: adults ?? 0,
        children: children ?? 0,
        exempt_adults: exempt ?? 0,
        exemption_reason: draft.reason,
      },
      no_stay: draft.noStay,
      receipt: received ? { amount: amount ?? 0, method: draft.method, on: draft.on } : null,
    };
  }
}

/** Every problem given by the API. */
export function taxErrors(error: unknown): string[] {
  const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
  const details = body?.error?.details ?? [];
  return details.length > 0
    ? details
    : [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'];
}
