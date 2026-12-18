import { isPlatformBrowser } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import {
  ChangeDetectionStrategy,
  Component,
  PLATFORM_ID,
  computed,
  effect,
  inject,
  input,
  signal,
  untracked,
} from '@angular/core';
import { Meta, Title } from '@angular/platform-browser';
import { RouterLink } from '@angular/router';
import { firstValueFrom } from 'rxjs';

import { Redirect } from '../../../shared/redirect';
import { CurrentPage } from '../pages/data-access/current-page';
import { Lang } from '../pages/data-access/pages.models';
import { BOOKING_TEXT, clock, longDate, money } from './booking-texts';
import { BookingApi, TrackedBooking, TrackedStatus } from './data-access/booking.api';

/** Statuses of a booking whose stay is expected. */
const OPEN: readonly TrackedStatus[] = ['attente_virement', 'confirmee', 'acompte_recu', 'soldee'];

/**
 * The guest's tracking page (F007), reached by the random link of the confirmation email: the
 * stay, amounts, payments received, how to pay, by card too (F027), and the expected arrival time.
 */
@Component({
  selector: 'app-tracking-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink],
  template: `
    @let t = text();
    <section class="mx-auto flex max-w-3xl flex-col gap-6 px-4 py-10">
      <h1 class="text-3xl font-semibold tracking-tight">{{ t.tracking }}</h1>
      @if (booking(); as b) {
        @if (justConfirmed()) {
          <p class="rounded-md bg-primary/10 p-3" role="status" data-testid="confirmed">
            {{ t.confirmed(b.reference) }}
          </p>
        }
        <section class="rounded-lg border p-4">
          <p>
            <span class="font-medium">{{ t.reference }} :</span> {{ b.reference }} ·
            <span data-testid="status">{{ t.status[b.status] }}</span>
          </p>
          <p>{{ t.from(long(b.arrival), long(b.departure)) }}</p>
          <p>{{ t.guests(b.adults, b.children) }}</p>
          <dl class="mt-3 grid max-w-md grid-cols-[1fr_auto] gap-x-4 gap-y-1 text-sm">
            <dt>{{ t.nights(b.amounts.nights) }}</dt>
            <dd class="text-right">{{ eur(b.amounts.nights_total) }}</dd>
            @if (b.amounts.promotion) {
              <dt>{{ t.promotion(b.amounts.promotion) }}</dt>
              <dd class="text-right">−{{ eur(b.amounts.discount) }}</dd>
            }
            @if (b.amounts.cleaning_fee > 0) {
              <dt>{{ t.cleaning }}</dt>
              <dd class="text-right">{{ eur(b.amounts.cleaning_fee) }}</dd>
            }
            @for (option of b.amounts.options; track option.name) {
              <dt>{{ option.name }}</dt>
              <dd class="text-right">{{ eur(option.price) }}</dd>
            }
            <dt class="font-semibold">{{ t.total }}</dt>
            <dd class="text-right font-semibold">{{ eur(b.amounts.stay_total) }}</dd>
            @if (b.amounts.balance_due) {
              <dt>{{ t.deposit }}</dt>
              <dd class="text-right">{{ eur(b.amounts.deposit) }}</dd>
              <dt>{{ t.balance(long(b.amounts.balance_due)) }}</dt>
              <dd class="text-right">{{ eur(b.amounts.balance) }}</dd>
            }
            <dt>{{ t.paid }}</dt>
            <dd class="text-right" data-testid="paid">{{ eur(b.amounts.paid) }}</dd>
            @if (b.amounts.tourist_tax > 0) {
              <dt class="text-muted-foreground">{{ t.tax }}</dt>
              <dd class="text-right text-muted-foreground">{{ eur(b.amounts.tourist_tax) }}</dd>
            }
          </dl>
          @if (b.amounts.tourist_tax > 0 && isOpen(b)) {
            <p class="mt-2 text-sm text-muted-foreground" data-testid="tax-note">
              @if (b.tourist_tax_received) {
                {{ t.taxReceived }}
              } @else {
                {{ t.taxNote }}
                @if (b.tourist_tax_methods.length > 0) {
                  {{ t.taxHow(taxMethods(b)) }}
                }
              }
            </p>
          }
        </section>

        @if (b.invoices?.length) {
          <section class="rounded-lg border p-4" data-testid="invoices">
            <h2 class="text-lg font-semibold">{{ t.invoices }}</h2>
            <ul class="mt-2 flex flex-col gap-2 text-sm">
              @for (invoice of b.invoices; track invoice.id) {
                <li class="flex flex-wrap items-center justify-between gap-2">
                  <span>
                    {{ t.invoiceKinds[invoice.kind] }} {{ invoice.number }} ·
                    {{ long(invoice.issued_on) }} · {{ eur(invoice.total) }}
                  </span>
                  <a class="underline" [href]="pdfUrl(invoice.id)" download>{{ t.download }}</a>
                </li>
              }
            </ul>
          </section>
        }

        @if (b.status === 'paiement_abandonne') {
          <section class="rounded-lg border p-4" data-testid="abandoned">
            <p>{{ t.abandoned }}</p>
            <a class="underline" [routerLink]="b.lang === 'en' ? '/en' : '/'">{{ t.bookAgain }}</a>
          </section>
        } @else if (b.status === 'en_paiement' || b.payable_online > 0 || b.transfer_due) {
          <section class="flex flex-col gap-3 rounded-lg border p-4" data-testid="payment">
            <h2 class="text-lg font-semibold">{{ t.payTitle }}</h2>
            @if (b.status === 'en_paiement') {
              @if (payment() === 'done') {
                <p role="status">{{ t.checking }}</p>
              }
              @if (b.hold_until) {
                <p>{{ t.held(hour(b.hold_until)) }}</p>
              }
            }
            @if (b.status === 'attente_virement' && b.transfer_due) {
              <p data-testid="transfer">
                {{
                  t.transferDue(eur(b.amounts.stay_total - b.amounts.paid), long(b.transfer_due))
                }}
              </p>
            }
            <div class="flex flex-wrap gap-3">
              @if (toPay(b) > 0) {
                <button
                  type="button"
                  class="inline-flex h-11 items-center rounded-md bg-primary px-6 font-medium text-primary-foreground hover:opacity-90 disabled:opacity-60"
                  [disabled]="busy()"
                  (click)="pay()"
                >
                  {{ t.payCard(eur(toPay(b))) }}
                </button>
              }
              @if (b.status === 'en_paiement') {
                <button
                  type="button"
                  class="inline-flex h-11 items-center rounded-md border px-4 hover:bg-muted disabled:opacity-60"
                  [disabled]="busy()"
                  (click)="giveUp()"
                >
                  {{ t.giveUp }}
                </button>
              }
            </div>
            @if (paymentError()) {
              <p class="text-sm text-destructive" role="alert">{{ paymentError() }}</p>
            }
          </section>
        }

        <section class="rounded-lg border p-4">
          <h2 class="text-lg font-semibold">{{ t.rules }}</h2>
          <ul class="mt-1 list-inside list-disc text-sm">
            <li>{{ t.arrivalFrom(time(b.arrival_from)) }}</li>
            <li>{{ t.departureBefore(time(b.departure_before)) }}</li>
            <li>{{ t.pets(b.pets_allowed) }}</li>
            <li data-testid="cancellation">{{ b.cancellation_policy }}</li>
          </ul>
          @if (isOpen(b) && b.amounts.paid < b.amounts.stay_total && b.instructions) {
            <h3 class="mt-3 font-semibold">{{ t.howToPay }}</h3>
            <div class="rich-text text-sm" [innerHTML]="b.instructions"></div>
          }
        </section>

        @if (isOpen(b)) {
          <section class="flex flex-col gap-2 rounded-lg border p-4">
            <h2 class="text-lg font-semibold">{{ t.arrivalTime }} : {{ time(b.arrival_time) }}</h2>
            @if (b.arrival_time_changeable) {
              <form
                class="flex flex-wrap items-end gap-2 text-sm"
                (submit)="$event.preventDefault(); changeTime(+slot.value)"
              >
                <label class="flex flex-col gap-1">
                  {{ t.changeTime }}
                  <select
                    #slot
                    class="h-10 w-32 rounded-md border border-input px-2"
                    name="arrivalTime"
                  >
                    @for (minutes of b.arrival_slots; track minutes) {
                      <option [value]="minutes" [selected]="minutes === b.arrival_time">
                        {{ time(minutes) }}
                      </option>
                    }
                  </select>
                </label>
                <button
                  type="submit"
                  class="inline-flex h-10 items-center rounded-md bg-primary px-4 font-medium text-primary-foreground hover:opacity-90"
                >
                  {{ t.save }}
                </button>
              </form>
              @if (timeSaved()) {
                <p class="text-sm" role="status">{{ t.timeSaved }}</p>
              }
            } @else {
              <p class="text-sm text-muted-foreground">{{ t.tooLate }}</p>
            }
            @if (timeError()) {
              <p class="text-sm text-destructive" role="alert">{{ timeError() }}</p>
            }
          </section>
        }
      } @else if (notFound()) {
        <p role="alert">{{ t.notFound }}</p>
      } @else if (loadError()) {
        <p role="alert">{{ t.error }}</p>
      }
    </section>
  `,
})
export class TrackingPage {
  readonly lang = input<Lang>('fr');
  readonly token = input.required<string>();
  /** Set when arriving from the booking form. */
  readonly confirmed = input<string | undefined>();
  /** Set by the payment page: `done` or `cancelled` (proves nothing, ADR-0024). */
  readonly payment = input<string | undefined>();

  private readonly api = inject(BookingApi);
  private readonly redirect = inject(Redirect);
  private readonly browser = isPlatformBrowser(inject(PLATFORM_ID));
  private readonly current = inject(CurrentPage);
  private readonly title = inject(Title);
  private readonly meta = inject(Meta);

  protected readonly booking = signal<TrackedBooking | null>(null);
  protected readonly notFound = signal(false);
  protected readonly loadError = signal(false);
  protected readonly timeSaved = signal(false);
  protected readonly timeError = signal('');
  protected readonly busy = signal(false);
  protected readonly paymentError = signal('');
  protected readonly justConfirmed = computed(() => {
    const booking = this.booking();
    return (
      booking !== null &&
      (this.payment() === 'done' || this.confirmed() !== undefined) &&
      booking.status !== 'attente_virement' &&
      this.isOpen(booking)
    );
  });
  /** The booking's own language once loaded, the page's before. */
  private readonly shown = computed(() => this.booking()?.lang ?? this.lang());
  protected readonly text = computed(() => BOOKING_TEXT[this.shown()]);

  constructor() {
    effect(() => {
      const token = this.token();
      this.current.alternates.set({
        fr: `/reservation/${token}`,
        en: `/en/booking/${token}`,
      });
      this.meta.updateTag({ name: 'robots', content: 'noindex' });
      this.title.setTitle(`${BOOKING_TEXT[this.lang()].tracking} - La Petite Grange`);
      const back = this.payment() === 'done';
      void untracked(() => (back ? this.comeBack(token) : this.load(token)));
    });
  }

  protected eur(cents: number): string {
    return money(cents, this.shown());
  }

  protected long(date: string): string {
    return longDate(date, this.shown());
  }

  protected time(minutes: number): string {
    return clock(minutes);
  }

  /** Time of day in France. */
  protected hour(instant: string): string {
    return new Intl.DateTimeFormat('fr-FR', {
      timeZone: 'Europe/Paris',
      hour: '2-digit',
      minute: '2-digit',
    }).format(new Date(instant));
  }

  protected taxMethods(booking: TrackedBooking): string {
    const names = this.text().taxMethods;
    return booking.tourist_tax_methods.map((method) => names[method]).join(', ');
  }

  protected isOpen(booking: TrackedBooking): boolean {
    return OPEN.includes(booking.status);
  }

  /** What the button pays, in cents. */
  protected toPay(booking: TrackedBooking): number {
    return booking.status === 'en_paiement'
      ? booking.amounts.deposit - booking.amounts.paid
      : booking.payable_online;
  }

  protected async pay(): Promise<void> {
    this.busy.set(true);
    this.paymentError.set('');
    try {
      const { url } = await firstValueFrom(this.api.pay(this.token()));
      this.redirect.to(url);
    } catch (error) {
      this.paymentError.set(this.message(error));
      // The page may be out of date: paid or released meanwhile.
      await this.load(this.token());
    } finally {
      this.busy.set(false);
    }
  }

  protected async giveUp(): Promise<void> {
    if (!confirm(this.text().giveUpSure)) {
      return;
    }
    this.busy.set(true);
    this.paymentError.set('');
    try {
      await firstValueFrom(this.api.giveUp(this.token()));
    } catch (error) {
      this.paymentError.set(this.message(error));
    } finally {
      await this.load(this.token());
      this.busy.set(false);
    }
  }

  /** Asks the provider before showing the booking; left to the browser, once. */
  private async comeBack(token: string): Promise<void> {
    if (!this.browser) {
      return;
    }
    try {
      await firstValueFrom(this.api.checkPayment(token));
    } catch {
      // The background task of the API asks again; the page shows the current state.
    }
    await this.load(token);
  }

  private message(error: unknown): string {
    const body =
      error instanceof HttpErrorResponse
        ? (error.error as { error?: { details?: string[]; message?: string } } | null)
        : null;
    return body?.error?.details?.join(' ') ?? body?.error?.message ?? this.text().error;
  }

  protected async changeTime(minutes: number): Promise<void> {
    this.timeSaved.set(false);
    this.timeError.set('');
    try {
      await firstValueFrom(this.api.changeArrivalTime(this.token(), minutes));
      await this.load(this.token());
      this.timeSaved.set(true);
    } catch (error) {
      this.timeError.set(this.message(error));
    }
  }

  protected pdfUrl(id: number): string {
    return this.api.invoicePdfUrl(this.token(), id);
  }

  private async load(token: string): Promise<void> {
    try {
      this.booking.set(await firstValueFrom(this.api.track(token)));
      this.notFound.set(false);
      this.loadError.set(false);
    } catch (error) {
      this.booking.set(null);
      if (error instanceof HttpErrorResponse && error.status === 404) {
        this.notFound.set(true);
      } else {
        this.loadError.set(true);
      }
    }
  }
}
