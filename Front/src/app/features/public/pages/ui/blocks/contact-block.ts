import { HttpErrorResponse } from '@angular/common/http';
import { ChangeDetectionStrategy, Component, effect, inject, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, Router } from '@angular/router';
import { firstValueFrom } from 'rxjs';

import { parseIso, todayInParis } from '../../../../../shared/dates/dates';
import { ContactApi } from '../../data-access/contact.api';
import { Lang } from '../../data-access/pages.models';

const TEXT = {
  fr: {
    title: 'Formulaire de contact',
    name: 'Nom',
    email: 'E-mail',
    dates: 'Dates souhaitées (facultatif)',
    arrival: 'Arrivée',
    departure: 'Départ',
    message: 'Message',
    privacy: (months: number) =>
      `Vos données servent uniquement à vous répondre et sont supprimées au bout de ${months} mois.`,
    send: 'Envoyer',
    sending: 'Envoi en cours…',
    sent: 'Merci ! Votre message est envoyé, nous vous répondrons par e-mail.',
    another: 'Envoyer un autre message',
    refused: 'Le message n’a pas pu être envoyé :',
    error: 'réessayez plus tard.',
  },
  en: {
    title: 'Contact form',
    name: 'Name',
    email: 'Email',
    dates: 'Wished dates (optional)',
    arrival: 'Arrival',
    departure: 'Departure',
    message: 'Message',
    privacy: (months: number) =>
      `Your details are only used to answer you and are deleted after ${months} ${
        months > 1 ? 'months' : 'month'
      }.`,
    send: 'Send',
    sending: 'Sending…',
    sent: 'Thank you! Your message has been sent, we will answer by email.',
    another: 'Send another message',
    refused: 'The message could not be sent:',
    error: 'please try again later.',
  },
};

/** The date if it is a real one: the address of the page can hold anything. */
function dateOf(value: string | null): string {
  return parseIso(value) ? value! : '';
}

/**
 * "Contact" block (F017): the visitor writes to the owners. The dates chosen in the calendar
 * come by the address of the page (`?arrival=…&departure=…`).
 */
@Component({
  selector: 'app-contact-block',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    @let t = text;
    <section id="contact" class="mx-auto max-w-3xl px-4" [attr.aria-label]="t.title">
      <div class="rounded-lg border bg-background p-4 text-foreground">
        @if (sent()) {
          <div role="status" data-testid="sent">
            <p>{{ t.sent }}</p>
            <button type="button" class="mt-3 text-sm underline" (click)="sent.set(false)">
              {{ t.another }}
            </button>
          </div>
        } @else {
          <form class="flex flex-col gap-4 text-sm" (submit)="$event.preventDefault(); submit()">
            <div class="grid gap-3 @lg:grid-cols-2">
              <label class="flex flex-col gap-1">
                {{ t.name }}
                <input
                  #nameField
                  class="h-10 rounded-md border border-input bg-background px-2"
                  name="name"
                  autocomplete="name"
                  required
                  maxlength="80"
                  [value]="name()"
                  (input)="name.set(nameField.value)"
                />
              </label>
              <label class="flex flex-col gap-1">
                {{ t.email }}
                <input
                  #emailField
                  class="h-10 rounded-md border border-input bg-background px-2"
                  type="email"
                  name="email"
                  autocomplete="email"
                  required
                  maxlength="254"
                  [value]="email()"
                  (input)="email.set(emailField.value)"
                />
              </label>
            </div>
            <fieldset>
              <legend class="mb-1">{{ t.dates }}</legend>
              <div class="flex flex-wrap gap-3">
                <label class="flex flex-col gap-1">
                  {{ t.arrival }}
                  <input
                    #arrivalField
                    class="h-10 rounded-md border border-input bg-background px-2"
                    type="date"
                    name="arrival"
                    [min]="today"
                    [required]="departure() !== ''"
                    [value]="arrival()"
                    (change)="arrival.set(arrivalField.value)"
                  />
                </label>
                <label class="flex flex-col gap-1">
                  {{ t.departure }}
                  <input
                    #departureField
                    class="h-10 rounded-md border border-input bg-background px-2"
                    type="date"
                    name="departure"
                    [min]="arrival() || today"
                    [required]="arrival() !== ''"
                    [value]="departure()"
                    (change)="departure.set(departureField.value)"
                  />
                </label>
              </div>
            </fieldset>
            <label class="flex flex-col gap-1">
              {{ t.message }}
              <textarea
                #messageField
                class="min-h-32 rounded-md border border-input bg-background p-2"
                name="message"
                required
                maxlength="4000"
                [value]="message()"
                (input)="message.set(messageField.value)"
              ></textarea>
            </label>
            <!-- Left empty by people; robots fill it. -->
            <input
              #websiteField
              class="hidden"
              tabindex="-1"
              autocomplete="off"
              aria-hidden="true"
              name="website"
              (input)="website.set(websiteField.value)"
            />
            @if (retention(); as months) {
              <p class="text-xs text-muted-foreground" data-testid="privacy">
                {{ t.privacy(months) }}
              </p>
            }
            @if (errors().length > 0) {
              <div role="alert" class="text-destructive">
                <p>{{ t.refused }}</p>
                <ul class="list-inside list-disc">
                  @for (error of errors(); track error) {
                    <li>{{ error }}</li>
                  }
                </ul>
              </div>
            }
            <div>
              <button
                type="submit"
                class="inline-flex h-11 items-center rounded-md bg-primary px-6 font-medium text-primary-foreground hover:opacity-90 disabled:opacity-60"
                [disabled]="busy()"
              >
                {{ busy() ? t.sending : t.send }}
              </button>
            </div>
          </form>
        }
      </div>
    </section>
  `,
})
export class ContactBlockView {
  private readonly api = inject(ContactApi);
  private readonly query = toSignal(inject(ActivatedRoute).queryParamMap);
  private readonly lang: Lang = inject(Router).url.startsWith('/en') ? 'en' : 'fr';
  protected readonly text = TEXT[this.lang];
  protected readonly today = todayInParis();

  protected readonly name = signal('');
  protected readonly email = signal('');
  protected readonly arrival = signal('');
  protected readonly departure = signal('');
  protected readonly message = signal('');
  protected readonly website = signal('');
  protected readonly retention = signal<number | null>(null);
  protected readonly busy = signal(false);
  protected readonly sent = signal(false);
  protected readonly errors = signal<string[]>([]);

  constructor() {
    effect(() => {
      const query = this.query();
      const arrival = dateOf(query?.get('arrival') ?? null);
      const departure = dateOf(query?.get('departure') ?? null);
      if (arrival && departure) {
        this.arrival.set(arrival);
        this.departure.set(departure);
      }
    });
    void this.load();
  }

  protected async submit(): Promise<void> {
    if (this.busy()) {
      return;
    }
    this.busy.set(true);
    this.errors.set([]);
    try {
      await firstValueFrom(
        this.api.send({
          name: this.name(),
          email: this.email(),
          arrival: this.arrival() || null,
          departure: this.departure() || null,
          message: this.message(),
          lang: this.lang,
          website: this.website(),
        }),
      );
      this.message.set('');
      this.sent.set(true);
    } catch (error) {
      const body =
        error instanceof HttpErrorResponse
          ? (error.error as { error?: { message?: string; details?: string[] } } | null)
          : null;
      const details = body?.error?.details ?? [];
      // Only the mistakes (422) and the limit (429) are told in the language of the page.
      const told = error instanceof HttpErrorResponse && error.status === 429;
      this.errors.set(
        details.length > 0 ? details : [(told && body?.error?.message) || this.text.error],
      );
    } finally {
      this.busy.set(false);
    }
  }

  private async load(): Promise<void> {
    try {
      this.retention.set((await firstValueFrom(this.api.info())).retention_months);
    } catch {
      this.retention.set(null);
    }
  }
}
