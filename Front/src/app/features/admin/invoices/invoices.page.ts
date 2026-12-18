import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ConfirmDialog } from '../../../shared/confirm/confirm-dialog';
import { IsoDate, formatLong, formatShort, todayInParis } from '../../../shared/dates/dates';
import { Channel, PricesApi } from '../prices/data-access/prices.api';
import { formatPercent, parseEuros, parsePercent } from '../prices/data-access/price-math';
import {
  Invoice,
  InvoiceSettings,
  InvoicesApi,
  VatRegime,
  VatScreen,
  invoiceErrors,
  kindName,
  money,
} from './data-access/invoices.api';

type Section = 'issuer' | 'regime' | 'threshold' | 'commission';

const MENTION = 'TVA non applicable, art. 293 B du CGI';

/**
 * "Factures et TVA" (F012, ADR-0029): the issuer of the invoices, the dated VAT regimes, the
 * turnover threshold and the invoices issued, with the accountant's export.
 */
@Component({
  selector: 'app-invoices-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports, ConfirmDialog],
  template: `
    <section class="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Factures et TVA</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          La facture d'une réservation directe est émise dès qu'elle est soldée, ou à la demande
          depuis la réservation. Une facture émise ne change plus : pour la corriger, annulez-la par
          un avoir puis émettez-en une nouvelle. Faites valider ces réglages par votre comptable.
        </p>
      </div>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger les factures et la TVA.</p>
      }
      @if (view(); as v) {
        @if (v.alert; as alert) {
          <p
            class="rounded-lg border border-amber-500 p-3 text-sm"
            role="alert"
            data-testid="alert"
          >
            Chiffre d'affaires {{ alert.year }} : {{ money(alert.turnover) }}, soit
            {{ share(alert.turnover, alert.threshold) }} % du seuil de {{ money(alert.threshold) }}.
            Parlez-en à votre comptable : rien ne change tout seul.
          </p>
        }
        @if (v.waiting > 0) {
          <p
            class="rounded-lg border border-destructive p-3 text-sm"
            role="alert"
            data-testid="waiting"
          >
            {{ v.waiting }} réservation(s) soldée(s) attendent leur facture : renseignez le nom et
            l'adresse de l'émetteur ci-dessous.
          </p>
        }

        <form
          class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
          aria-label="Émetteur des factures"
          (submit)="
            $event.preventDefault();
            saveIssuer(v, issuerName.value, issuerAddress.value, siret.value, issuerEmail.value)
          "
        >
          <h2 class="text-lg font-semibold">Émetteur des factures</h2>
          <p class="text-muted-foreground">
            Affiché en haut de chaque facture. Les factures déjà émises gardent l'émetteur de leur
            date.
          </p>
          <label class="flex flex-col gap-1">
            Nom (ou raison sociale)
            <input
              #issuerName
              class="h-9 rounded-md border border-input px-2"
              name="issuerName"
              autocomplete="organization"
              [value]="v.settings.issuer.name"
            />
          </label>
          <label class="flex flex-col gap-1">
            Adresse
            <textarea
              #issuerAddress
              class="min-h-20 rounded-md border border-input p-2"
              name="issuerAddress"
              autocomplete="street-address"
              [value]="v.settings.issuer.address"
            ></textarea>
          </label>
          <div class="flex flex-wrap gap-3">
            <label class="flex flex-col gap-1">
              SIRET (facultatif)
              <input
                #siret
                class="h-9 w-48 rounded-md border border-input px-2"
                name="siret"
                inputmode="numeric"
                [value]="v.settings.issuer.siret"
              />
            </label>
            <label class="flex flex-col gap-1">
              E-mail (facultatif)
              <input
                #issuerEmail
                class="h-9 w-72 rounded-md border border-input px-2"
                type="email"
                name="issuerEmail"
                [value]="v.settings.issuer.email"
              />
            </label>
          </div>
          <div class="flex items-center gap-3">
            <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
            @if (saved() === 'issuer') {
              <span class="text-muted-foreground" role="status">Émetteur enregistré.</span>
            }
          </div>
          @if (failed() === 'issuer') {
            <ul class="list-inside list-disc text-destructive" role="alert">
              @for (error of errors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
        </form>

        <section class="flex flex-col gap-3 rounded-lg border p-4 text-sm" data-testid="regimes">
          <h2 class="text-lg font-semibold">TVA</h2>
          <p class="text-muted-foreground">
            Vos prix restent saisis TTC. Quand vous êtes assujettis, chaque ligne de la facture est
            ventilée en HT et TVA ; la taxe de séjour n'a jamais de TVA. Chaque réservation garde le
            régime du jour où elle a été faite.
          </p>
          <ul class="flex flex-col divide-y rounded-md border">
            @for (regime of v.regimes; track regime.starts_on) {
              <li
                class="flex flex-wrap items-center justify-between gap-2 p-3"
                [attr.data-regime]="regime.starts_on"
              >
                <span>
                  {{ regime.started ? 'Depuis le' : 'À partir du' }} {{ long(regime.starts_on) }} :
                  @if (regime.liable) {
                    <strong>assujettis, {{ percent(regime.rate_bp) }} %</strong>
                    (n° {{ regime.vat_number }})
                  } @else {
                    <strong>non assujettis</strong> « {{ regime.mention }} »
                  }
                  @if (regime.current) {
                    <span class="ml-1 rounded bg-primary px-1.5 text-xs text-primary-foreground"
                      >en vigueur</span
                    >
                  }
                </span>
                @if (!regime.started) {
                  <button
                    hlmBtn
                    variant="ghost"
                    size="sm"
                    type="button"
                    (click)="removing.set(regime)"
                  >
                    Supprimer
                  </button>
                }
              </li>
            }
          </ul>
          <form
            class="flex flex-col gap-3"
            aria-label="Nouveau régime de TVA"
            (submit)="
              $event.preventDefault();
              addRegime(startsOn.value, rate.value, vatNumber.value, mention.value)
            "
          >
            <h3 class="font-semibold">Changer de régime</h3>
            <div class="flex flex-wrap items-end gap-3">
              <label class="flex flex-col gap-1">
                À partir du
                <input
                  #startsOn
                  class="h-9 rounded-md border border-input px-2"
                  type="date"
                  name="startsOn"
                  [min]="today"
                  [value]="today"
                />
              </label>
              <fieldset class="flex gap-4">
                <legend class="sr-only">Assujettissement</legend>
                <label class="flex items-center gap-2">
                  <input
                    type="radio"
                    name="liable"
                    [checked]="!liable()"
                    (change)="liable.set(false)"
                  />
                  Non assujettis
                </label>
                <label class="flex items-center gap-2">
                  <input
                    type="radio"
                    name="liable"
                    [checked]="liable()"
                    (change)="liable.set(true)"
                  />
                  Assujettis à la TVA
                </label>
              </fieldset>
            </div>
            <div class="flex flex-wrap items-end gap-3" [hidden]="!liable()">
              <label class="flex flex-col gap-1">
                Taux (%)
                <input
                  #rate
                  class="h-9 w-24 rounded-md border border-input px-2 text-right"
                  name="rate"
                  inputmode="decimal"
                  value="10"
                />
              </label>
              <label class="flex flex-col gap-1">
                N° de TVA intracommunautaire
                <input
                  #vatNumber
                  class="h-9 w-56 rounded-md border border-input px-2"
                  name="vatNumber"
                />
              </label>
            </div>
            <label class="flex flex-col gap-1" [hidden]="liable()">
              Mention écrite sur les factures
              <input
                #mention
                class="h-9 rounded-md border border-input px-2"
                name="mention"
                [value]="defaultMention"
              />
            </label>
            <div class="flex items-center gap-3">
              <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
              @if (saved() === 'regime') {
                <span class="text-muted-foreground" role="status">Régime enregistré.</span>
              }
              @if (saved() === 'commission') {
                <span class="text-muted-foreground" role="status">
                  TVA sur la commission désactivée.
                </span>
              }
            </div>
            @if (failed() === 'regime' || failed() === 'commission') {
              <ul class="list-inside list-disc text-destructive" role="alert">
                @for (error of errors(); track error) {
                  <li>{{ error }}</li>
                }
              </ul>
            }
          </form>
        </section>

        <form
          class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
          aria-label="Seuil de chiffre d'affaires"
          (submit)="$event.preventDefault(); saveThreshold(v, threshold.value, alertShare.value)"
        >
          <h2 class="text-lg font-semibold">Seuil de chiffre d'affaires</h2>
          <p class="text-muted-foreground">
            Facultatif, par exemple le seuil de franchise de TVA indiqué par votre comptable. Le
            chiffre d'affaires de l'année (toutes plateformes) est comparé au seuil : une alerte
            s'affiche, rien n'est appliqué tout seul.
          </p>
          <div class="flex flex-wrap items-end gap-3">
            <label class="flex flex-col gap-1">
              Seuil (€, vide : aucun)
              <input
                #threshold
                class="h-9 w-36 rounded-md border border-input px-2 text-right"
                name="threshold"
                inputmode="decimal"
                [value]="v.settings.threshold === null ? '' : v.settings.threshold / 100"
              />
            </label>
            <label class="flex flex-col gap-1">
              M'alerter à partir de (% du seuil)
              <input
                #alertShare
                class="h-9 w-24 rounded-md border border-input px-2 text-right"
                name="alertShare"
                inputmode="decimal"
                [value]="percent(v.settings.alert_bp)"
              />
            </label>
          </div>
          <div class="flex items-center gap-3">
            <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
            @if (saved() === 'threshold') {
              <span class="text-muted-foreground" role="status">Seuil enregistré.</span>
            }
          </div>
          @if (failed() === 'threshold') {
            <ul class="list-inside list-disc text-destructive" role="alert">
              @for (error of errors(); track error) {
                <li>{{ error }}</li>
              }
            </ul>
          }
        </form>
      }

      <section class="flex flex-col gap-3 rounded-lg border p-4 text-sm">
        <h2 class="text-lg font-semibold">Factures émises</h2>
        <form
          class="flex flex-wrap items-end gap-3"
          aria-label="Période des factures"
          (submit)="$event.preventDefault(); show(fromField.value, toField.value)"
        >
          <label class="flex flex-col gap-1">
            Émises du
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
            Télécharger (CSV pour le comptable)
          </a>
        </form>
        @if (listErrors().length > 0) {
          <ul class="list-inside list-disc text-destructive" role="alert">
            @for (error of listErrors(); track error) {
              <li>{{ error }}</li>
            }
          </ul>
        }
        <div class="overflow-x-auto">
          <table class="w-full text-left" data-testid="invoices">
            <thead class="text-muted-foreground">
              <tr>
                <th class="p-2 font-medium" scope="col">Numéro</th>
                <th class="p-2 font-medium" scope="col">Date</th>
                <th class="p-2 font-medium" scope="col">Réservation</th>
                <th class="p-2 font-medium" scope="col">Client</th>
                <th class="p-2 text-right font-medium" scope="col">TTC</th>
                <th class="p-2 font-medium" scope="col"><span class="sr-only">PDF</span></th>
              </tr>
            </thead>
            <tbody>
              @for (invoice of invoices(); track invoice.id) {
                <tr class="border-t" [attr.data-invoice]="invoice.number">
                  <td class="p-2">
                    {{ kind(invoice.kind) }} {{ invoice.number }}
                    @if (invoice.cancelled_by) {
                      <span class="block text-xs text-muted-foreground"
                        >annulée par l'avoir {{ invoice.cancelled_by }}</span
                      >
                    }
                    @if (invoice.cancels) {
                      <span class="block text-xs text-muted-foreground"
                        >annule {{ invoice.cancels }}</span
                      >
                    }
                  </td>
                  <td class="p-2">{{ short(invoice.issued_on) }}</td>
                  <td class="p-2">
                    <a
                      class="underline"
                      [routerLink]="['/admin/reservations', invoice.booking_id]"
                      >{{ invoice.booking }}</a
                    >
                  </td>
                  <td class="p-2">{{ invoice.guest_name }}</td>
                  <td class="p-2 text-right tabular-nums">{{ money(invoice.included) }}</td>
                  <td class="p-2">
                    <a class="underline" [href]="pdfUrl(invoice.id)" download>PDF</a>
                  </td>
                </tr>
              } @empty {
                <tr>
                  <td class="p-2 text-muted-foreground" colspan="6">
                    Aucune facture sur cette période.
                  </td>
                </tr>
              }
            </tbody>
          </table>
        </div>
      </section>
    </section>

    <app-confirm-dialog
      [open]="removing() !== null"
      [title]="'Supprimer le régime du ' + (removing() ? long(removing()!.starts_on) : '') + ' ?'"
      description="Il n'a pas encore commencé : le régime précédent reste en vigueur."
      confirmLabel="Supprimer"
      [destructive]="true"
      (confirmed)="removeRegime()"
      (cancelled)="removing.set(null)"
    />
    <app-confirm-dialog
      [open]="commission().length > 0"
      title="Désactiver la TVA sur la commission des plateformes ?"
      [description]="commissionText()"
      confirmLabel="Désactiver"
      (confirmed)="dropCommissionVat()"
      (cancelled)="commission.set([])"
    />
  `,
})
export class InvoicesPage {
  private readonly api = inject(InvoicesApi);
  private readonly prices = inject(PricesApi);

  protected readonly today = todayInParis();
  protected readonly defaultMention = MENTION;
  protected readonly money = money;
  protected readonly kind = kindName;
  protected readonly percent = formatPercent;
  protected readonly short = formatShort;

  protected readonly view = signal<VatScreen | null>(null);
  protected readonly loadError = signal(false);
  protected readonly liable = signal(false);
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly saved = signal<Section | ''>('');
  protected readonly failed = signal<Section | ''>('');
  /** Regime to delete once confirmed. */
  protected readonly removing = signal<VatRegime | null>(null);
  /** Platforms whose commission is counted with VAT, proposed to switch off. */
  protected readonly commission = signal<Channel[]>([]);
  protected readonly commissionText = computed(
    () =>
      `Assujettis, vous récupérez la TVA facturée par ${this.commission()
        .map((channel) => channel.name)
        .join(
          ', ',
        )} : leur commission ne vous coûte plus que son montant HT. Les prix déjà enregistrés ne changent pas.`,
  );

  protected readonly from = signal<IsoDate>(`${this.today.slice(0, 4)}-01-01`);
  protected readonly to = signal<IsoDate>(`${this.today.slice(0, 4)}-12-31`);
  protected readonly invoices = signal<Invoice[]>([]);
  protected readonly listErrors = signal<string[]>([]);
  protected readonly exportUrl = computed(() => this.api.exportUrl(this.from(), this.to()));

  constructor() {
    void this.load();
    void this.loadInvoices();
  }

  protected long(date: IsoDate): string {
    return formatLong(date, { weekday: false });
  }

  protected share(turnover: number, threshold: number): string {
    return Math.floor((turnover * 100) / threshold).toString();
  }

  protected pdfUrl(id: number): string {
    return this.api.pdfUrl(id);
  }

  protected show(from: IsoDate, to: IsoDate): void {
    if (!from || !to || from > to) {
      this.listErrors.set(['Période : choisissez le premier puis le dernier jour.']);
      return;
    }
    this.from.set(from);
    this.to.set(to);
    void this.loadInvoices();
  }

  protected async saveIssuer(
    view: VatScreen,
    name: string,
    address: string,
    siret: string,
    email: string,
  ): Promise<void> {
    const settings: InvoiceSettings = {
      ...view.settings,
      issuer: { name, address, siret, email },
    };
    if (await this.act('issuer', () => firstValueFrom(this.api.saveSettings(settings)))) {
      await this.loadInvoices();
    }
  }

  protected async saveThreshold(view: VatScreen, threshold: string, share: string): Promise<void> {
    const cents = threshold.trim() === '' ? null : parseEuros(threshold);
    const bp = parsePercent(share);
    const errors = [
      ...(threshold.trim() !== '' && cents === null
        ? ['Seuil : un montant en euros, par exemple 85000.']
        : []),
      ...(bp === null || bp === 0 ? ['Alerte : un pourcentage du seuil, entre 1 et 100.'] : []),
    ];
    if (errors.length > 0 || bp === null) {
      this.refuse('threshold', errors);
      return;
    }
    const settings: InvoiceSettings = { ...view.settings, threshold: cents, alert_bp: bp };
    await this.act('threshold', () => firstValueFrom(this.api.saveSettings(settings)));
  }

  protected async addRegime(
    startsOn: string,
    rate: string,
    vatNumber: string,
    mention: string,
  ): Promise<void> {
    const liable = this.liable();
    const bp = liable ? parsePercent(rate) : 0;
    if (!startsOn || bp === null) {
      this.refuse('regime', [
        ...(startsOn ? [] : ['Choisissez le premier jour du régime.']),
        ...(bp === null ? ['Taux : un pourcentage, par exemple 10.'] : []),
      ]);
      return;
    }
    const added = await this.act('regime', () =>
      firstValueFrom(
        this.api.addRegime({
          starts_on: startsOn,
          liable,
          rate_bp: bp,
          vat_number: liable ? vatNumber : '',
          mention: liable ? '' : mention,
        }),
      ),
    );
    if (added && liable) {
      await this.proposeCommission();
    }
  }

  protected async removeRegime(): Promise<void> {
    const regime = this.removing();
    this.removing.set(null);
    if (regime) {
      await this.act('regime', () => firstValueFrom(this.api.deleteRegime(regime.starts_on)));
    }
  }

  protected async dropCommissionVat(): Promise<void> {
    const channels = this.commission();
    this.commission.set([]);
    await this.act('commission', async () => {
      for (const channel of channels) {
        await firstValueFrom(
          this.prices.saveRates(channel.code, {
            commission_bp: channel.commission_bp,
            payment_fees_bp: channel.payment_fees_bp,
            vat_on_commission: false,
          }),
        );
      }
    });
  }

  /** Becoming liable: the platforms whose commission is counted with VAT. */
  private async proposeCommission(): Promise<void> {
    try {
      const book = await firstValueFrom(this.prices.book());
      this.commission.set(book.channels.filter((channel) => channel.vat_on_commission));
    } catch {
      this.commission.set([]);
    }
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
      this.refuse(section, invoiceErrors(error));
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

  private async loadInvoices(): Promise<void> {
    const [from, to] = [this.from(), this.to()];
    try {
      const invoices = await firstValueFrom(this.api.issued(from, to));
      if (from === this.from() && to === this.to()) {
        this.invoices.set(invoices);
        this.listErrors.set([]);
      }
    } catch (error) {
      this.listErrors.set(invoiceErrors(error));
    }
  }
}
