import { ChangeDetectionStrategy, Component, inject, signal } from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { LOGIN_PATH } from '../../../core/auth/auth.guard';
import { AuthStore } from '../../../core/auth/auth.store';
import { ChannelsApi } from '../channels/data-access/channels.api';
import { ContactMessagesApi } from '../contact/data-access/contact-messages.api';
import { InvoicesApi, ThresholdAlert, money } from '../invoices/data-access/invoices.api';
import { MessagingApi } from '../messaging/data-access/messaging.api';
import { ReviewsAdminApi } from '../reviews/data-access/reviews-admin.api';
import { TouristTaxApi } from '../tourist-tax/data-access/tourist-tax.api';

/** Admin home: entry points to the admin features (the full dashboard comes later). */
@Component({
  selector: 'app-admin-dashboard-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [RouterLink, HlmButtonImports],
  template: `
    <section class="mx-auto max-w-3xl px-4 py-10">
      <div class="flex items-center justify-between gap-4">
        <h1 class="text-2xl font-semibold">Espace administrateur</h1>
        <button hlmBtn variant="outline" type="button" (click)="logout()">Se déconnecter</button>
      </div>
      <p class="mt-2 text-muted-foreground">Connecté en tant que {{ store.user()?.email }}.</p>
      <nav class="mt-8 flex flex-wrap gap-2" aria-label="Administration">
        <a hlmBtn variant="outline" routerLink="/admin/reservations">Réservations</a>
        <a hlmBtn variant="outline" routerLink="/admin/messages-recus">
          Messages reçus
          @if (unreadMessages() > 0) {
            <span
              class="rounded bg-primary px-1.5 text-xs text-primary-foreground"
              data-testid="unread"
              >{{ unreadMessages() }} non lu{{ unreadMessages() > 1 ? 's' : '' }}</span
            >
          }
        </a>
        <a hlmBtn variant="outline" routerLink="/admin/avis">
          Avis
          @if (waitingReviews() > 0) {
            <span
              class="rounded bg-primary px-1.5 text-xs text-primary-foreground"
              data-testid="waiting-reviews"
              >{{ waitingReviews() }} à modérer</span
            >
          }
        </a>
        <a hlmBtn variant="outline" routerLink="/admin/pages">Pages du site</a>
        <a hlmBtn variant="outline" routerLink="/admin/medias">Médiathèque</a>
        <a hlmBtn variant="outline" routerLink="/admin/apparence">Apparence</a>
        <a hlmBtn variant="outline" routerLink="/admin/referencement">Référencement</a>
        <a hlmBtn variant="outline" routerLink="/admin/fermetures">Fermetures</a>
        <a hlmBtn variant="outline" routerLink="/admin/calendriers">Calendriers iCal</a>
        <a hlmBtn variant="outline" routerLink="/admin/plateformes">Plateformes</a>
        <a hlmBtn variant="outline" routerLink="/admin/tarifs">Tarifs</a>
        <a hlmBtn variant="outline" routerLink="/admin/promotions">Promotions et options</a>
        <a hlmBtn variant="outline" routerLink="/admin/statistiques">Statistiques</a>
        <a hlmBtn variant="outline" routerLink="/admin/taxe-de-sejour">Taxe de séjour</a>
        <a hlmBtn variant="outline" routerLink="/admin/factures">Factures et TVA</a>
        <a hlmBtn variant="outline" routerLink="/admin/regles">Règles du gîte</a>
        <a hlmBtn variant="outline" routerLink="/admin/modeles">Modèles de messages</a>
        <a hlmBtn variant="outline" routerLink="/admin/messages">Envoi des messages</a>
      </nav>
      @if (platformOutage()) {
        <p
          class="mt-6 rounded-lg border border-destructive p-3 text-sm"
          role="alert"
          data-testid="platform-outage"
        >
          Les échanges avec Airbnb et Booking sont interrompus.
          <a routerLink="/admin/plateformes" class="underline">Voir les plateformes</a>
        </p>
      }
      @if (renewalDue()) {
        <p
          class="mt-6 rounded-lg border border-destructive p-3 text-sm"
          role="alert"
          data-testid="renewal"
        >
          Le classement du gîte est à renouveler.
          <a routerLink="/admin/taxe-de-sejour" class="underline">Voir la taxe de séjour</a>
        </p>
      }
      @if (threshold(); as alert) {
        <p
          class="mt-6 rounded-lg border border-amber-500 p-3 text-sm"
          role="alert"
          data-testid="threshold"
        >
          Le chiffre d'affaires {{ alert.year }} atteint {{ money(alert.turnover) }}, près du seuil
          de {{ money(alert.threshold) }}.
          <a routerLink="/admin/factures" class="underline">Voir les factures et la TVA</a>
        </p>
      }
      @if (messageProblems() > 0) {
        <p class="mt-6 rounded-lg border border-destructive p-3 text-sm" role="alert">
          {{ messageProblems() }}
          {{
            messageProblems() === 1
              ? "message n'a pas pu être envoyé"
              : "messages n'ont pas pu être envoyés"
          }}.
          <a routerLink="/admin/messages" class="underline">Voir l'envoi des messages</a>
        </p>
      }
    </section>
  `,
})
export class DashboardPage {
  protected readonly store = inject(AuthStore);
  private readonly router = inject(Router);
  private readonly messaging = inject(MessagingApi);
  private readonly contact = inject(ContactMessagesApi);
  private readonly reviews = inject(ReviewsAdminApi);
  private readonly touristTax = inject(TouristTaxApi);
  private readonly channels = inject(ChannelsApi);
  private readonly invoices = inject(InvoicesApi);
  protected readonly money = money;
  /** The year's turnover nears the threshold typed by the owners (F012). */
  protected readonly threshold = signal<ThresholdAlert | null>(null);
  /** Failed or to-check messages (F025). */
  protected readonly messageProblems = signal(0);
  /** Messages of the contact form to read (F017). */
  protected readonly unreadMessages = signal(0);
  /** Reviews waiting for the moderation (F015). */
  protected readonly waitingReviews = signal(0);
  /** The classification of the cottage ends soon or has ended (F011). */
  protected readonly renewalDue = signal(false);

  /** The channel manager has not answered for a while (F013). */
  protected readonly platformOutage = signal(false);

  constructor() {
    void this.loadOutage();
    void this.loadProblems();
    void this.loadUnread();
    void this.loadWaiting();
    void this.loadRenewal();
    void this.loadThreshold();
  }

  private async loadThreshold(): Promise<void> {
    try {
      const alert = await firstValueFrom(this.invoices.alert());
      this.threshold.set(typeof alert?.threshold === 'number' ? alert : null);
    } catch {
      this.threshold.set(null);
    }
  }

  private async loadOutage(): Promise<void> {
    try {
      this.platformOutage.set((await firstValueFrom(this.channels.outage())).outage);
    } catch {
      this.platformOutage.set(false);
    }
  }

  private async loadRenewal(): Promise<void> {
    try {
      this.renewalDue.set((await firstValueFrom(this.touristTax.screen())).renewal_due);
    } catch {
      this.renewalDue.set(false);
    }
  }

  private async loadWaiting(): Promise<void> {
    try {
      this.waitingReviews.set((await firstValueFrom(this.reviews.waiting())).count);
    } catch {
      this.waitingReviews.set(0);
    }
  }

  private async loadUnread(): Promise<void> {
    try {
      this.unreadMessages.set((await firstValueFrom(this.contact.unread())).count);
    } catch {
      this.unreadMessages.set(0);
    }
  }

  private async loadProblems(): Promise<void> {
    try {
      this.messageProblems.set((await firstValueFrom(this.messaging.problems())).count);
    } catch {
      this.messageProblems.set(0);
    }
  }

  protected async logout(): Promise<void> {
    await this.store.logout();
    await this.router.navigateByUrl(LOGIN_PATH);
  }
}
