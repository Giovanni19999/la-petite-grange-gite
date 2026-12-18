import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, inject, input, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { Observable, firstValueFrom } from 'rxjs';

import { formatLong, formatShort, todayInParis } from '../../../shared/dates/dates';
import { clockTime } from '../house-rules/house-rules.page';
import { PaymentInfoApi } from '../house-rules/data-access/payment-info.api';
import { ApiErrorBody } from '../pages/data-access/admin-pages.models';
import { euros, parseEuros } from '../prices/data-access/price-math';
import { RichTextEditor } from '../../../shared/rich-text/rich-text-editor';
import { BookingInvoices } from '../invoices/ui/booking-invoices';
import { BookingTax } from '../tourist-tax/ui/booking-tax';
import { smsCount } from '../templates/data-access/sms-count';
import { MessageTemplate, TemplatesApi } from '../templates/data-access/templates.api';
import {
  BookingDetail,
  BookingsApi,
  Guest,
  CancellationPreview,
  ManualDraft,
  STATUS_LABELS,
  isOpen,
} from './data-access/bookings.api';

/** Method of the payments recorded by the site itself (F027). */
const CARD_METHOD = 'Carte (Stripe)';

/** A manual message being prepared (F016). */
interface ManualState {
  code: string;
  draft: ManualDraft;
  email: { subject: string; body: string } | null;
  sms: string | null;
  withEmail: boolean;
  withSms: boolean;
}

const GUEST_FIELDS: readonly { key: keyof Guest; label: string }[] = [
  { key: 'first_name', label: 'Prénom' },
  { key: 'last_name', label: 'Nom' },
  { key: 'email', label: 'E-mail' },
  { key: 'phone', label: 'Téléphone' },
  { key: 'street', label: 'Adresse' },
  { key: 'postcode', label: 'Code postal' },
  { key: 'town', label: 'Ville' },
  { key: 'country', label: 'Pays' },
];

const MESSAGE_STATUS: Record<string, string> = {
  pending: 'En attente',
  sending: 'En cours d’envoi',
  sent: 'Envoyé',
  failed: 'Échec',
  to_check: 'À vérifier',
  disabled: 'Non envoyé (SMS désactivés)',
};

/** Detail of a booking (F007): conditions, payments received, cancellation, history. */
@Component({
  selector: 'app-booking-detail-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [DatePipe, RouterLink, HlmButtonImports, RichTextEditor, BookingTax, BookingInvoices],
  template: `
    <section class="mx-auto flex max-w-4xl flex-col gap-6 px-4 py-8">
      <a routerLink="/admin/reservations" class="text-sm text-muted-foreground hover:underline">
        ← Réservations
      </a>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger la réservation.</p>
      }
      @if (booking(); as b) {
        <div>
          <h1 class="text-2xl font-semibold">Réservation {{ b.reference }}</h1>
          <p class="mt-1" data-testid="status">
            {{ statusLabel(b) }}
            @if (b.cancel_reason) {
              — {{ b.cancel_reason }}
            }
          </p>
          @if (b.status === 'en_paiement' && b.hold_until) {
            <p class="text-sm text-muted-foreground" data-testid="hold">
              Le voyageur paie par carte : ses dates sont gardées jusqu'à
              {{ b.hold_until | date: 'HH:mm' }}, puis libérées si rien n'est payé.
            </p>
          }
          @if (b.status === 'attente_virement' && b.transfer_due) {
            <p class="text-sm" data-testid="transfer">
              Réservation de dernière minute : virement de
              {{ money(b.amounts.stay_total - b.amounts.paid) }} attendu au plus tard le
              {{ short(b.transfer_due) }}.
            </p>
          }
        </div>

        <section class="grid gap-4 rounded-lg border p-4 sm:grid-cols-2">
          <div>
            <h2 class="font-semibold">Séjour</h2>
            <p>Du {{ long(b.arrival) }} au {{ long(b.departure) }}</p>
            <p>
              {{ b.adults }} adulte(s), {{ b.children }} enfant(s) · arrivée prévue à
              {{ clock(b.arrival_time) }}
            </p>
            <p class="text-sm text-muted-foreground">
              Réservé le {{ b.created_at | date: 'dd/MM/yyyy HH:mm' }} en
              {{ b.lang === 'fr' ? 'français' : 'anglais' }} · conditions acceptées (version
              {{ b.terms.version }})
            </p>
            <p class="mt-1 text-sm">
              <a class="underline" [href]="b.tracking_link" target="_blank" rel="noopener">
                Page de suivi du voyageur
              </a>
            </p>
          </div>
          <div>
            <h2 class="font-semibold">Voyageur</h2>
            <p>{{ b.guest.first_name }} {{ b.guest.last_name }}</p>
            <p>
              <a class="underline" [href]="'mailto:' + b.guest.email">{{ b.guest.email }}</a> ·
              <a class="underline" [href]="'tel:' + b.guest.phone">{{ b.guest.phone }}</a>
            </p>
            <p>
              {{ b.guest.street }}, {{ b.guest.postcode }} {{ b.guest.town }}, {{ b.guest.country }}
            </p>
            @if (b.message) {
              <p class="mt-1 text-sm italic">« {{ b.message }} »</p>
            }
            <button
              hlmBtn
              variant="outline"
              size="sm"
              type="button"
              class="mt-2"
              (click)="editGuest(b)"
            >
              Modifier les coordonnées
            </button>
          </div>
        </section>

        @if (guestDraft(); as g) {
          <form
            class="grid gap-3 rounded-lg border p-4 sm:grid-cols-2"
            aria-label="Coordonnées du voyageur"
            (submit)="$event.preventDefault(); saveGuest(b)"
          >
            @for (field of guestFields; track field.key) {
              <label class="flex flex-col gap-1 text-sm">
                {{ field.label }}
                <input
                  #input
                  class="h-9 rounded-md border border-input px-2"
                  [name]="field.key"
                  [value]="g[field.key]"
                  (input)="patchGuest(field.key, input.value)"
                />
              </label>
            }
            <label class="flex flex-col gap-1 text-sm">
              Heure d'arrivée prévue
              <select
                #time
                class="h-9 rounded-md border border-input px-2"
                name="arrivalTime"
                (change)="arrivalTime.set(+time.value)"
              >
                @for (slot of b.arrival_slots; track slot) {
                  <option [value]="slot" [selected]="slot === arrivalTime()">
                    {{ clock(slot) }}
                  </option>
                }
              </select>
            </label>
            <div class="flex items-end gap-2">
              <button hlmBtn type="submit" [disabled]="busy()">Valider</button>
              <button hlmBtn variant="outline" type="button" (click)="guestDraft.set(null)">
                Annuler
              </button>
            </div>
          </form>
        }

        <section class="rounded-lg border p-4">
          <h2 class="font-semibold">Montants (copiés à la réservation)</h2>
          <dl class="mt-2 grid max-w-md grid-cols-[1fr_auto] gap-x-4 gap-y-1 text-sm">
            <dt>{{ b.amounts.nights }} nuit(s)</dt>
            <dd class="text-right">{{ money(b.amounts.nights_total) }}</dd>
            @if (b.amounts.promotion) {
              <dt>Promotion « {{ b.amounts.promotion }} »</dt>
              <dd class="text-right">−{{ money(b.amounts.discount) }}</dd>
            }
            <dt>Ménage</dt>
            <dd class="text-right">{{ money(b.amounts.cleaning_fee) }}</dd>
            @for (option of b.amounts.options; track option.name) {
              <dt>{{ option.name }}</dt>
              <dd class="text-right">{{ money(option.price) }}</dd>
            }
            <dt class="font-semibold">Prix du séjour</dt>
            <dd class="text-right font-semibold">{{ money(b.amounts.stay_total) }}</dd>
            <dt>
              Acompte
              @if (b.deposit_percent) {
                ({{ b.deposit_percent }} %)
              }
            </dt>
            <dd class="text-right">{{ money(b.amounts.deposit) }}</dd>
            <dt>
              Solde
              {{ b.amounts.balance_due ? 'avant le ' + short(b.amounts.balance_due) : '' }}
            </dt>
            <dd class="text-right">{{ money(b.amounts.balance) }}</dd>
            <dt>Taxe de séjour (à l'arrivée)</dt>
            <dd class="text-right">{{ money(b.amounts.tourist_tax) }}</dd>
            <dt class="font-semibold">Déjà reçu</dt>
            <dd class="text-right font-semibold" data-testid="paid">{{ money(b.amounts.paid) }}</dd>
          </dl>
        </section>

        <app-booking-invoices [booking]="b" />

        <section class="flex flex-col gap-3 rounded-lg border p-4">
          <h2 class="font-semibold">Paiements et remboursements</h2>
          <ul class="text-sm">
            @for (payment of b.payments; track $index) {
              <li [attr.data-kind]="payment.kind">
                {{ short(payment.paid_on) }} ·
                {{ payment.kind === 'refund' ? 'Remboursement de ' : ''
                }}{{ money(payment.amount) }} · {{ payment.method }}
                @if (payment.note) {
                  · {{ payment.note }}
                }
                <span class="text-muted-foreground"
                  >({{
                    payment.author ?? (payment.method === cardMethod ? 'site' : 'compte supprimé')
                  }})</span
                >
              </li>
            } @empty {
              <li class="text-muted-foreground">Aucun paiement noté.</li>
            }
          </ul>
          @if (open(b.status) && b.amounts.paid < b.amounts.stay_total) {
            <form
              class="flex flex-wrap items-end gap-3 text-sm"
              aria-label="Noter un paiement reçu"
              (submit)="
                $event.preventDefault();
                recordPayment(b, amount.value, paidOn.value, method.value, note.value)
              "
            >
              <label class="flex flex-col gap-1">
                Montant (€)
                <input
                  #amount
                  class="h-9 w-28 rounded-md border border-input px-2 text-right"
                  name="amount"
                  inputmode="decimal"
                  [value]="suggested(b)"
                />
              </label>
              <label class="flex flex-col gap-1">
                Reçu le
                <input
                  #paidOn
                  class="h-9 rounded-md border border-input px-2"
                  type="date"
                  name="paidOn"
                  [value]="today"
                />
              </label>
              <label class="flex flex-col gap-1">
                Mode
                <select #method class="h-9 rounded-md border border-input px-2" name="method">
                  @for (choice of methods(); track choice) {
                    <option [value]="choice">{{ choice }}</option>
                  }
                </select>
              </label>
              <label class="flex flex-col gap-1">
                Note (facultatif)
                <input #note class="h-9 rounded-md border border-input px-2" name="note" />
              </label>
              <button hlmBtn type="submit" [disabled]="busy()">Noter le paiement</button>
            </form>
          }
        </section>

        @if (open(b.status)) {
          <app-booking-tax [booking]="b.id" (changed)="load()" />
        }

        @if (b.refundable_online > 0) {
          <form
            class="flex flex-col gap-2 rounded-lg border p-4 text-sm"
            aria-label="Rembourser par carte"
            (submit)="
              $event.preventDefault(); refundOnline(b, onlineAmount.value, onlineNote.value)
            "
          >
            <h2 class="font-semibold">Rembourser par carte</h2>
            <p class="text-muted-foreground">
              L'argent repart tout de suite sur la carte du voyageur et le remboursement est noté.
              Au plus {{ money(b.refundable_online) }}.
            </p>
            <div class="flex flex-wrap items-end gap-3">
              <label class="flex flex-col gap-1">
                Montant (€)
                <input
                  #onlineAmount
                  class="h-9 w-28 rounded-md border border-input px-2 text-right"
                  name="onlineAmount"
                  inputmode="decimal"
                  [value]="onlineRefundLeft(b)"
                />
              </label>
              <label class="flex flex-col gap-1">
                Note (facultatif)
                <input
                  #onlineNote
                  class="h-9 rounded-md border border-input px-2"
                  name="onlineNote"
                />
              </label>
              <button hlmBtn type="submit" [disabled]="busy()">Rembourser par carte</button>
            </div>
          </form>
        }

        @if (errors().length > 0) {
          <ul class="list-inside list-disc text-sm text-destructive" role="alert">
            @for (error of errors(); track error) {
              <li>{{ error }}</li>
            }
          </ul>
        }

        @if (open(b.status) && dueDate(b) && b.amounts.paid < b.amounts.stay_total) {
          <form
            class="flex flex-wrap items-end gap-3 rounded-lg border p-4 text-sm"
            [attr.aria-label]="
              b.transfer_due
                ? 'Accorder un délai pour le virement'
                : 'Accorder un délai pour le solde'
            "
            (submit)="$event.preventDefault(); grantMoreTime(b, newDue.value)"
          >
            <label class="flex flex-col gap-1">
              Nouvelle échéance {{ b.transfer_due ? 'du virement' : 'du solde' }} (le voyageur n'est
              pas prévenu automatiquement)
              <input
                #newDue
                class="h-9 rounded-md border border-input px-2"
                type="date"
                name="balanceDue"
                [min]="today"
                [max]="b.arrival"
                [value]="dueDate(b)"
              />
            </label>
            <button hlmBtn variant="outline" type="submit" [disabled]="busy()">
              Accorder un délai
            </button>
          </form>
        }

        @if (open(b.status) && manualTemplates().length > 0) {
          <section class="flex flex-col gap-3 rounded-lg border p-4 text-sm" data-testid="manual">
            <h2 class="font-semibold">Envoyer un message au voyageur</h2>
            <div class="flex flex-wrap items-end gap-2">
              <label class="flex flex-col gap-1">
                Modèle
                <select
                  #manualCode
                  class="h-9 rounded-md border border-input px-2"
                  name="manualCode"
                >
                  @for (template of manualTemplates(); track template.code) {
                    <option [value]="template.code">{{ template.name }}</option>
                  }
                </select>
              </label>
              <button
                hlmBtn
                variant="outline"
                size="sm"
                type="button"
                (click)="prepare(b, manualCode.value)"
              >
                Préparer
              </button>
            </div>
            @if (manual(); as m) {
              <form
                class="flex flex-col gap-3"
                aria-label="Message à envoyer"
                (submit)="$event.preventDefault(); sendManual(b, m)"
              >
                @if (m.draft.already_sent) {
                  <p class="text-amber-900">
                    « {{ m.draft.name }} » a déjà été envoyé pour cette réservation.
                  </p>
                }
                @if (m.email) {
                  <label class="flex items-center gap-2">
                    <input
                      type="checkbox"
                      name="withEmail"
                      [checked]="m.withEmail"
                      (change)="toggleManual('withEmail')"
                    />
                    E-mail à {{ b.guest.email }}
                  </label>
                  @if (m.withEmail) {
                    <label class="flex flex-col gap-1">
                      Objet
                      <input
                        #manualSubject
                        class="h-9 rounded-md border border-input px-2"
                        name="manualSubject"
                        [value]="m.email.subject"
                        (input)="patchManualEmail({ subject: manualSubject.value })"
                      />
                    </label>
                    <app-rich-text-editor
                      label="Texte de l'e-mail"
                      [value]="m.email.body"
                      (valueChange)="patchManualEmail({ body: $event })"
                    />
                  }
                }
                @if (m.sms !== null) {
                  <label class="flex items-center gap-2">
                    <input
                      type="checkbox"
                      name="withSms"
                      [checked]="m.withSms"
                      (change)="toggleManual('withSms')"
                    />
                    SMS au {{ b.guest.phone }}
                  </label>
                  @if (m.withSms) {
                    <textarea
                      #manualSms
                      class="min-h-24 rounded-md border border-input p-2"
                      name="manualSms"
                      aria-label="Texte du SMS"
                      [value]="m.sms"
                      (input)="patchManualSms(manualSms.value)"
                    ></textarea>
                    <span class="text-xs text-muted-foreground">
                      {{ smsLength(m.sms).length }} caractères · {{ smsLength(m.sms).segments }} SMS
                    </span>
                  }
                }
                <div>
                  <button hlmBtn type="submit" [disabled]="busy()">Envoyer</button>
                </div>
              </form>
            }
            @if (manualSent()) {
              <p class="text-muted-foreground" role="status">Message mis en file d'envoi.</p>
            }
          </section>
        }

        @if (b.status === 'annulee') {
          <section class="flex flex-col gap-3 rounded-lg border p-4 text-sm" data-testid="refunds">
            <h2 class="font-semibold">Remboursement</h2>
            <p>
              Annulée {{ b.cancelled_by === 'owners' ? 'par vous' : 'à la demande du voyageur' }} ·
              remboursement dû : {{ money(b.refund_due ?? 0) }} · déjà remboursé :
              {{ money(b.refunded) }}
              @if ((b.refund_due ?? 0) > b.refunded) {
                ·
                <strong>reste à rembourser : {{ money((b.refund_due ?? 0) - b.refunded) }}</strong>
              }
            </p>
            @if (b.amounts.paid > b.refunded) {
              <form
                class="flex flex-wrap items-end gap-3"
                aria-label="Noter un remboursement"
                (submit)="
                  $event.preventDefault();
                  recordRefund(
                    b,
                    refundAmount.value,
                    refundOn.value,
                    refundMethod.value,
                    refundNote.value
                  )
                "
              >
                <label class="flex flex-col gap-1">
                  Montant remboursé (€)
                  <input
                    #refundAmount
                    class="h-9 w-28 rounded-md border border-input px-2 text-right"
                    name="refundAmount"
                    inputmode="decimal"
                    [value]="refundLeft(b)"
                  />
                </label>
                <label class="flex flex-col gap-1">
                  Le
                  <input
                    #refundOn
                    class="h-9 rounded-md border border-input px-2"
                    type="date"
                    name="refundOn"
                    [value]="today"
                  />
                </label>
                <label class="flex flex-col gap-1">
                  Par
                  <select
                    #refundMethod
                    class="h-9 rounded-md border border-input px-2"
                    name="refundMethod"
                  >
                    @for (choice of methods(); track choice) {
                      <option [value]="choice">{{ choice }}</option>
                    }
                  </select>
                </label>
                <label class="flex flex-col gap-1">
                  Note (facultatif)
                  <input
                    #refundNote
                    class="h-9 rounded-md border border-input px-2"
                    name="refundNote"
                  />
                </label>
                <button hlmBtn type="submit" [disabled]="busy()">Noter le remboursement</button>
              </form>
              <p class="text-xs text-muted-foreground">
                Vous pouvez rembourser plus que dû (geste commercial), jamais plus que ce qui a été
                reçu.
              </p>
            }
          </section>
        }

        @if (open(b.status)) {
          <section
            class="flex flex-col gap-2 rounded-lg border border-destructive/40 p-4"
            data-testid="cancel"
          >
            <h2 class="font-semibold">Annuler la réservation</h2>
            <p class="text-sm text-muted-foreground">
              Les dates sont libérées tout de suite. Le remboursement se fait ensuite, par carte si
              le voyageur a payé ainsi, sinon hors du site puis se note ici.
              {{ b.cancellation_policy }}
            </p>
            <div class="flex flex-wrap gap-4 text-sm" role="radiogroup" aria-label="Qui annule">
              <label class="flex items-center gap-2">
                <input
                  type="radio"
                  name="cancelBy"
                  value="guest"
                  [checked]="cancelBy() === 'guest'"
                  (change)="chooseCancelBy(b, 'guest')"
                />
                À la demande du voyageur
              </label>
              <label class="flex items-center gap-2">
                <input
                  type="radio"
                  name="cancelBy"
                  value="owners"
                  [checked]="cancelBy() === 'owners'"
                  (change)="chooseCancelBy(b, 'owners')"
                />
                Par nous (tout est remboursé)
              </label>
            </div>
            @if (cancellation(); as c) {
              <p class="text-sm" data-testid="refund-due">
                Remboursement dû si vous annulez maintenant :
                <strong>{{ money(c.refund_due) }}</strong> (sur {{ money(c.paid) }} reçus).
              </p>
            }
            <label class="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                name="notifyGuest"
                [checked]="notifyGuest()"
                (change)="notifyGuest.set(!notifyGuest())"
              />
              Prévenir le voyageur (e-mail et SMS « Annulation »)
            </label>
            <label class="flex flex-col gap-1 text-sm">
              Motif
              <input
                #reason
                class="h-9 max-w-md rounded-md border border-input px-2"
                name="reason"
              />
            </label>
            <div>
              <button
                hlmBtn
                variant="destructive"
                type="button"
                [disabled]="busy()"
                (click)="cancel(b, reason.value)"
              >
                Annuler la réservation
              </button>
            </div>
          </section>
        }

        <details class="rounded-lg border p-3">
          <summary class="cursor-pointer font-semibold">Messages envoyés</summary>
          <ul class="mt-2 flex flex-col gap-1 text-sm" data-testid="messages">
            @for (message of b.messages; track message.id) {
              <li>
                {{ message.channel === 'email' ? 'E-mail' : 'SMS' }} à {{ message.recipient }} :
                {{ message.summary }} · {{ messageStatus(message.status) }}
                @if (message.error) {
                  ({{ message.error }})
                }
              </li>
            } @empty {
              <li class="text-muted-foreground">Aucun message.</li>
            }
          </ul>
        </details>

        <details class="rounded-lg border p-3">
          <summary class="cursor-pointer font-semibold">Historique</summary>
          <ul class="mt-2 flex flex-col gap-1 text-sm" data-testid="history">
            @for (event of b.events; track $index) {
              <li>
                {{ event.description }} · {{ event.author ?? 'site' }} ·
                <span class="text-muted-foreground">{{ event.at | date: 'dd/MM/yyyy HH:mm' }}</span>
              </li>
            }
          </ul>
        </details>
      }
    </section>
  `,
})
export class BookingDetailPage {
  private readonly api = inject(BookingsApi);
  private readonly paymentInfo = inject(PaymentInfoApi);
  private readonly templatesApi = inject(TemplatesApi);

  /** Route parameter. */
  readonly id = input.required<string>();

  protected readonly guestFields = GUEST_FIELDS;
  protected readonly today = todayInParis();
  protected readonly booking = signal<BookingDetail | null>(null);
  protected readonly methods = signal<string[]>([]);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly guestDraft = signal<Guest | null>(null);
  protected readonly arrivalTime = signal(0);
  /** Active templates sent by hand to the guest (F016). */
  protected readonly manualTemplates = signal<MessageTemplate[]>([]);
  protected readonly manual = signal<ManualState | null>(null);
  protected readonly manualSent = signal(false);
  /** Cancellation being prepared (F010). */
  protected readonly cancelBy = signal<'guest' | 'owners'>('guest');
  protected readonly notifyGuest = signal(true);
  protected readonly cancellation = signal<CancellationPreview | null>(null);
  protected readonly smsLength = smsCount;
  protected readonly money = euros;
  protected readonly short = formatShort;
  protected readonly clock = clockTime;
  protected readonly open = isOpen;
  protected readonly cardMethod = CARD_METHOD;

  constructor() {
    queueMicrotask(() => void this.load());
    void this.loadMethods();
    void this.loadManualTemplates();
  }

  protected long(date: string): string {
    return formatLong(date, { weekday: false });
  }

  protected statusLabel(booking: BookingDetail): string {
    return STATUS_LABELS[booking.status];
  }

  protected messageStatus(status: string): string {
    return MESSAGE_STATUS[status] ?? status;
  }

  /** What is still expected: the deposit, then the balance. */
  protected suggested(booking: BookingDetail): string {
    const amounts = booking.amounts;
    const left =
      amounts.paid < amounts.deposit
        ? amounts.deposit - amounts.paid
        : amounts.stay_total - amounts.paid;
    return euros(left).replace(' €', '');
  }

  /** Deadline the owners can postpone: the last-minute transfer or the balance. */
  protected dueDate(booking: BookingDetail): string | null {
    return booking.transfer_due ?? booking.amounts.balance_due;
  }

  protected editGuest(booking: BookingDetail): void {
    this.guestDraft.set({ ...booking.guest });
    this.arrivalTime.set(booking.arrival_time);
  }

  protected patchGuest(key: keyof Guest, value: string): void {
    this.guestDraft.update((guest) => (guest ? { ...guest, [key]: value } : guest));
  }

  protected async saveGuest(booking: BookingDetail): Promise<void> {
    const guest = this.guestDraft();
    if (
      guest &&
      (await this.act(() => this.api.updateGuest(booking.id, guest, this.arrivalTime())))
    ) {
      this.guestDraft.set(null);
    }
  }

  protected async recordPayment(
    booking: BookingDetail,
    amount: string,
    paidOn: string,
    method: string,
    note: string,
  ): Promise<void> {
    const cents = parseEuros(amount);
    if (cents === null || cents <= 0) {
      this.errors.set(['Montant : un montant en euros, par exemple 260 ou 260,50.']);
      return;
    }
    await this.act(() =>
      this.api.recordPayment(booking.id, { amount: cents, paid_on: paidOn, method, note }),
    );
  }

  protected async prepare(booking: BookingDetail, code: string): Promise<void> {
    this.errors.set([]);
    this.manualSent.set(false);
    try {
      const draft = await firstValueFrom(this.api.manualDraft(booking.id, code));
      this.manual.set({
        code,
        draft,
        email: draft.email ? { ...draft.email } : null,
        sms: draft.sms,
        withEmail: draft.email !== null,
        withSms: draft.sms !== null,
      });
    } catch (error) {
      this.errors.set(messages(error));
    }
  }

  protected toggleManual(field: 'withEmail' | 'withSms'): void {
    this.manual.update((state) => (state ? { ...state, [field]: !state[field] } : state));
  }

  protected patchManualEmail(changes: Partial<{ subject: string; body: string }>): void {
    this.manual.update((state) =>
      state?.email ? { ...state, email: { ...state.email, ...changes } } : state,
    );
  }

  protected patchManualSms(text: string): void {
    this.manual.update((state) => (state ? { ...state, sms: text } : state));
  }

  protected async sendManual(booking: BookingDetail, state: ManualState): Promise<void> {
    const again = state.draft.already_sent;
    if (again && !confirm(`« ${state.draft.name} » a déjà été envoyé. L'envoyer à nouveau ?`)) {
      return;
    }
    const sent = await this.act(() =>
      this.api.sendManual(booking.id, state.code, {
        email: state.withEmail ? state.email : null,
        sms: state.withSms ? state.sms : null,
        again,
      }),
    );
    if (sent) {
      this.manual.set(null);
      this.manualSent.set(true);
    }
  }

  private async loadManualTemplates(): Promise<void> {
    try {
      const templates = await firstValueFrom(this.templatesApi.list());
      this.manualTemplates.set(
        templates.filter(
          (template) =>
            template.moment.kind === 'manual' && template.recipient === 'guest' && template.active,
        ),
      );
    } catch {
      this.manualTemplates.set([]);
    }
  }

  protected async grantMoreTime(booking: BookingDetail, due: string): Promise<void> {
    if (!due) {
      this.errors.set(['Choisissez la nouvelle échéance.']);
      return;
    }
    await this.act(() => this.api.grantMoreTime(booking.id, due));
  }

  protected async cancel(booking: BookingDetail, reason: string): Promise<void> {
    if (reason.trim() === '') {
      this.errors.set(["Indiquez le motif de l'annulation."]);
      return;
    }
    if (!confirm(`Annuler la réservation ${booking.reference} et libérer ses dates ?`)) {
      return;
    }
    await this.act(() => this.api.cancel(booking.id, reason, this.cancelBy(), this.notifyGuest()));
  }

  protected async chooseCancelBy(booking: BookingDetail, by: 'guest' | 'owners'): Promise<void> {
    this.cancelBy.set(by);
    await this.loadCancellation(booking.id);
  }

  /** What is still to refund, as typed in the field. */
  protected refundLeft(booking: BookingDetail): string {
    const left = Math.max((booking.refund_due ?? 0) - booking.refunded, 0);
    return euros(left).replace(' €', '');
  }

  /** What is due to the guest, as far as it can be refunded by card. */
  protected onlineRefundLeft(booking: BookingDetail): string {
    const due = Math.max((booking.refund_due ?? 0) - booking.refunded, 0);
    const left = Math.min(due, booking.refundable_online);
    return left > 0 ? euros(left).replace(' €', '') : '';
  }

  protected async refundOnline(
    booking: BookingDetail,
    amount: string,
    note: string,
  ): Promise<void> {
    const cents = parseEuros(amount);
    if (cents === null || cents <= 0) {
      this.errors.set(['Montant : un montant en euros, par exemple 260 ou 260,50.']);
      return;
    }
    if (
      !confirm(`Rembourser ${euros(cents)} sur la carte du voyageur ? C'est immédiat et définitif.`)
    ) {
      return;
    }
    await this.act(() => this.api.refundOnline(booking.id, cents, note));
  }

  protected async recordRefund(
    booking: BookingDetail,
    amount: string,
    paidOn: string,
    method: string,
    note: string,
  ): Promise<void> {
    const cents = parseEuros(amount);
    if (cents === null || cents <= 0) {
      this.errors.set(['Montant : un montant en euros, par exemple 260 ou 260,50.']);
      return;
    }
    await this.act(() =>
      this.api.recordRefund(booking.id, { amount: cents, paid_on: paidOn, method, note }),
    );
  }

  private async loadCancellation(id: number): Promise<void> {
    try {
      this.cancellation.set(
        await firstValueFrom(this.api.cancellationPreview(id, this.cancelBy())),
      );
    } catch {
      this.cancellation.set(null);
    }
  }

  /** Runs a change, then reloads; false if it was refused. */
  private async act(change: () => Observable<unknown>): Promise<boolean> {
    this.busy.set(true);
    this.errors.set([]);
    try {
      await firstValueFrom(change());
      await this.load();
      return true;
    } catch (error) {
      this.errors.set(messages(error));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  protected async load(): Promise<void> {
    try {
      const booking = await firstValueFrom(this.api.detail(Number(this.id())));
      this.booking.set(booking);
      this.loadError.set(false);
      if (isOpen(booking.status)) {
        await this.loadCancellation(booking.id);
      }
    } catch {
      this.loadError.set(true);
    }
  }

  private async loadMethods(): Promise<void> {
    try {
      this.methods.set((await firstValueFrom(this.paymentInfo.info())).methods);
    } catch {
      this.methods.set([]);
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
