import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  signal,
} from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ConfirmDialog } from '../../../../shared/confirm/confirm-dialog';
import { formatShort } from '../../../../shared/dates/dates';
import { BookingStatus } from '../../bookings/data-access/bookings.api';
import {
  Invoice,
  InvoicesApi,
  inForce,
  invoiceErrors,
  kindName,
  money,
} from '../data-access/invoices.api';

/** Statuses of a booking that can be invoiced on request. */
const INVOICEABLE: readonly BookingStatus[] = ['confirmee', 'acompte_recu', 'soldee'];

/**
 * Invoices of a booking (F012): issued once it is paid in full or on request, cancelled by a
 * credit note after confirmation, never deleted.
 */
@Component({
  selector: 'app-booking-invoices',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports, ConfirmDialog],
  template: `
    <section class="flex flex-col gap-3 rounded-lg border p-4 text-sm" data-testid="invoices">
      <h2 class="font-semibold">Factures</h2>
      @if (invoices().length === 0) {
        <p class="text-muted-foreground">
          Aucune facture. Elle est émise automatiquement une fois la réservation soldée.
        </p>
      }
      <ul class="flex flex-col divide-y">
        @for (invoice of invoices(); track invoice.id) {
          <li class="flex flex-wrap items-center justify-between gap-2 py-2">
            <span>
              {{ kind(invoice.kind) }} <strong>{{ invoice.number }}</strong> du
              {{ short(invoice.issued_on) }} · {{ money(invoice.included) }}
              @if (invoice.cancelled_by) {
                <span class="text-muted-foreground"
                  >· annulée par l'avoir {{ invoice.cancelled_by }}</span
                >
              }
            </span>
            <span class="flex gap-2">
              <a hlmBtn variant="outline" size="sm" [href]="pdfUrl(invoice.id)" download>PDF</a>
              @if (inForce(invoice)) {
                <button
                  hlmBtn
                  variant="outline"
                  size="sm"
                  type="button"
                  [disabled]="busy()"
                  (click)="cancelling.set(invoice)"
                >
                  Annuler la facture
                </button>
              }
            </span>
          </li>
        }
      </ul>
      @if (canIssue()) {
        <div>
          <button hlmBtn size="sm" type="button" [disabled]="busy()" (click)="issue()">
            Émettre la facture maintenant
          </button>
        </div>
      }
      @if (done()) {
        <p class="text-muted-foreground" role="status">{{ done() }}</p>
      }
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
        @if (noIssuer()) {
          <a class="underline" routerLink="/admin/factures">Renseigner l'émetteur des factures</a>
        }
      }
    </section>

    <app-confirm-dialog
      [open]="cancelling() !== null"
      [title]="'Annuler la facture ' + (cancelling()?.number ?? '') + ' ?'"
      description="Un avoir du même montant est émis : la facture n'est pas supprimée. Vous pourrez ensuite émettre une nouvelle facture."
      confirmLabel="Émettre l'avoir"
      [destructive]="true"
      (confirmed)="cancel()"
      (cancelled)="cancelling.set(null)"
    />
  `,
})
export class BookingInvoices {
  private readonly api = inject(InvoicesApi);

  /** The booking, loaded again after each change: its invoices are read again too. */
  readonly booking = input.required<{ id: number; status: BookingStatus }>();

  protected readonly money = money;
  protected readonly kind = kindName;
  protected readonly short = formatShort;
  protected readonly inForce = inForce;

  protected readonly invoices = signal<Invoice[]>([]);
  protected readonly busy = signal(false);
  protected readonly done = signal('');
  protected readonly errors = signal<string[]>([]);
  protected readonly noIssuer = signal(false);
  /** Invoice to cancel once confirmed. */
  protected readonly cancelling = signal<Invoice | null>(null);
  protected readonly canIssue = computed(
    () =>
      INVOICEABLE.includes(this.booking().status) &&
      !this.invoices().some((invoice) => inForce(invoice)),
  );

  constructor() {
    effect(() => void this.load(this.booking().id));
  }

  protected pdfUrl(id: number): string {
    return this.api.pdfUrl(id);
  }

  protected async issue(): Promise<void> {
    const invoice = await this.act(() => firstValueFrom(this.api.issue(this.booking().id)));
    if (invoice) {
      this.done.set(`Facture ${invoice.number} émise.`);
    }
  }

  protected async cancel(): Promise<void> {
    const invoice = this.cancelling();
    this.cancelling.set(null);
    if (!invoice) {
      return;
    }
    const credit = await this.act(() => firstValueFrom(this.api.cancel(invoice.id)));
    if (credit) {
      this.done.set(`Facture ${invoice.number} annulée par l'avoir ${credit.number}.`);
    }
  }

  private async act(change: () => Promise<Invoice>): Promise<Invoice | null> {
    this.busy.set(true);
    this.done.set('');
    this.errors.set([]);
    this.noIssuer.set(false);
    try {
      const result = await change();
      await this.load(this.booking().id);
      return result;
    } catch (error) {
      this.errors.set(invoiceErrors(error));
      this.noIssuer.set(
        error instanceof Object &&
          'error' in error &&
          (error.error as { error?: { code?: string } } | null)?.error?.code === 'no_issuer',
      );
      return null;
    } finally {
      this.busy.set(false);
    }
  }

  private async load(id: number): Promise<void> {
    try {
      this.invoices.set(await firstValueFrom(this.api.ofBooking(id)));
    } catch {
      this.invoices.set([]);
    }
  }
}
