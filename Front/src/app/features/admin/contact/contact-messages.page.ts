import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { ConfirmDialog } from '../../../shared/confirm/confirm-dialog';
import { formatShort } from '../../../shared/dates/dates';
import { ApiErrorBody } from '../pages/data-access/admin-pages.models';
import {
  ContactMessage,
  ContactMessages,
  ContactMessagesApi,
} from './data-access/contact-messages.api';

/** "Messages reçus" (F017): the messages of the contact form, also received by email. */
@Component({
  selector: 'app-contact-messages-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [ConfirmDialog, DatePipe, RouterLink, HlmButtonImports],
  template: `
    <section class="mx-auto flex max-w-4xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Messages reçus</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Les messages du formulaire de contact. Chacun vous est aussi envoyé par e-mail : répondez
          depuis votre messagerie.
        </p>
      </div>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger les messages.</p>
      }
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-sm text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
      }

      @if (view(); as v) {
        <p class="text-sm" data-testid="unread">
          {{ v.messages.length }} message(s), dont {{ unread() }} non lu(s).
        </p>
        <ul class="flex flex-col gap-4">
          @for (message of v.messages; track message.id) {
            <li
              class="flex flex-col gap-2 rounded-lg border p-4 text-sm"
              [class.border-primary]="!message.read"
              [attr.data-message]="message.id"
            >
              <div class="flex flex-wrap items-baseline justify-between gap-2">
                <h2 class="text-base" [class.font-semibold]="!message.read">
                  {{ message.name }}
                  @if (!message.read) {
                    <span
                      class="ml-1 rounded bg-primary px-1.5 py-0.5 text-xs text-primary-foreground"
                      >Non lu</span
                    >
                  }
                </h2>
                <span class="text-muted-foreground">
                  {{ message.created_at | date: 'dd/MM/yyyy HH:mm' }}
                </span>
              </div>
              <p class="text-muted-foreground">
                {{ message.email }}
                @if (message.arrival && message.departure) {
                  · du {{ short(message.arrival) }} au {{ short(message.departure) }}
                }
                @if (message.lang === 'en') {
                  · écrit en anglais
                }
              </p>
              <p class="break-words whitespace-pre-line">{{ message.message }}</p>
              <div class="flex flex-wrap gap-2">
                <a hlmBtn size="sm" [href]="replyLink(message)" (click)="markRead(message, true)">
                  Répondre
                </a>
                <button
                  hlmBtn
                  size="sm"
                  variant="outline"
                  type="button"
                  [disabled]="busy()"
                  (click)="markRead(message, !message.read)"
                >
                  {{ message.read ? 'Marquer non lu' : 'Marquer lu' }}
                </button>
                <button
                  hlmBtn
                  size="sm"
                  variant="ghost"
                  type="button"
                  [disabled]="busy()"
                  (click)="toDelete.set(message)"
                >
                  Supprimer
                </button>
              </div>
            </li>
          } @empty {
            <li class="text-sm text-muted-foreground">Aucun message.</li>
          }
        </ul>

        <form
          class="flex flex-wrap items-end gap-4 rounded-lg border p-4 text-sm"
          aria-label="Conservation des messages"
          (submit)="$event.preventDefault(); saveRetention(months.value)"
        >
          <label class="flex flex-col gap-1">
            Supprimer les messages au bout de (mois, de 1 à 36)
            <input
              #months
              class="h-9 w-24 rounded-md border border-input px-2 text-right"
              name="retention"
              inputmode="numeric"
              [value]="v.retention_months"
            />
          </label>
          <button hlmBtn size="sm" type="submit" [disabled]="busy()">Valider</button>
          @if (saved()) {
            <span class="text-muted-foreground" role="status">Durée enregistrée.</span>
          }
          <p class="w-full text-xs text-muted-foreground">
            Cette durée est annoncée aux visiteurs sous le formulaire (RGPD). Une durée plus courte
            supprime les messages plus anciens dans l'heure.
          </p>
        </form>
      }
    </section>

    <app-confirm-dialog
      [open]="toDelete() !== null"
      [title]="'Supprimer le message de ' + (toDelete()?.name ?? '') + ' ?'"
      description="Le message et ses e-mails dans le journal d'envoi seront supprimés définitivement."
      confirmLabel="Supprimer"
      [destructive]="true"
      (confirmed)="remove()"
      (cancelled)="toDelete.set(null)"
    />
  `,
})
export class ContactMessagesPage {
  private readonly api = inject(ContactMessagesApi);

  protected readonly view = signal<ContactMessages | null>(null);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly saved = signal(false);
  protected readonly toDelete = signal<ContactMessage | null>(null);
  protected readonly unread = computed(
    () => this.view()?.messages.filter((message) => !message.read).length ?? 0,
  );
  protected readonly short = formatShort;

  constructor() {
    void this.load();
  }

  protected replyLink(message: ContactMessage): string {
    const subject = message.lang === 'en' ? 'Your message' : 'Votre message';
    return `mailto:${encodeURIComponent(message.email)}?subject=${encodeURIComponent(subject)}`;
  }

  protected async markRead(message: ContactMessage, read: boolean): Promise<void> {
    if (message.read !== read) {
      await this.act(() => firstValueFrom(this.api.markRead(message.id, read)));
    }
  }

  protected async remove(): Promise<void> {
    const message = this.toDelete();
    this.toDelete.set(null);
    if (message) {
      await this.act(() => firstValueFrom(this.api.delete(message.id)));
    }
  }

  protected async saveRetention(value: string): Promise<void> {
    const months = Number(value);
    if (!Number.isInteger(months) || months < 1 || months > 36) {
      this.errors.set(['Indiquez un nombre de mois entre 1 et 36.']);
      this.saved.set(false);
      return;
    }
    if (await this.act(() => firstValueFrom(this.api.saveRetention(months)))) {
      this.saved.set(true);
    }
  }

  /** Runs a change, then reloads; false if it was refused. */
  private async act(change: () => Promise<unknown>): Promise<boolean> {
    this.busy.set(true);
    this.errors.set([]);
    this.saved.set(false);
    try {
      await change();
      await this.load();
      return true;
    } catch (error) {
      const body = error instanceof HttpErrorResponse ? (error.error as ApiErrorBody | null) : null;
      const details = body?.error?.details ?? [];
      this.errors.set(
        details.length > 0
          ? details
          : [body?.error?.message ?? 'Une erreur est survenue, réessayez plus tard.'],
      );
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  private async load(): Promise<void> {
    try {
      this.view.set(await firstValueFrom(this.api.list()));
      this.loadError.set(false);
    } catch {
      this.loadError.set(true);
    }
  }
}
