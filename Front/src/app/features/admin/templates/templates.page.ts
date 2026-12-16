import { DatePipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { DomSanitizer, SafeHtml } from '@angular/platform-browser';
import { RouterLink } from '@angular/router';
import { HlmButtonImports } from '@spartan-ng/helm/button';
import { firstValueFrom } from 'rxjs';

import { RichTextEditor } from '../../../shared/rich-text/rich-text-editor';
import { ApiErrorBody } from '../pages/data-access/admin-pages.models';
import { smsCount } from './data-access/sms-count';
import {
  MessageTemplate,
  Moment,
  MomentKind,
  Preview,
  Recipient,
  TemplateChannel,
  TemplateLang,
  TemplateVersion,
  TemplatesApi,
  TextKey,
  clock,
  describeMoment,
} from './data-access/templates.api';

interface Draft {
  subject: string;
  body: string;
}

/** Settings as typed. */
interface SettingsDraft {
  name: string;
  kind: MomentKind;
  days: string;
  time: number;
  active: boolean;
}

const TIMES: readonly number[] = Array.from({ length: 48 }, (_, index) => index * 30);

function settingsOf(template: MessageTemplate): SettingsDraft {
  return {
    name: template.name,
    kind: template.moment.kind,
    days: String(template.moment.days),
    time: template.moment.time,
    active: template.active,
  };
}

/** The settings as the API takes them, or the problem. */
export function momentFrom(draft: SettingsDraft): Moment | string {
  const days = /^\d+$/.test(draft.days.trim()) ? Number(draft.days.trim()) : null;
  if ((draft.kind === 'before_arrival' || draft.kind === 'after_departure') && days === null) {
    return 'Nombre de jours : un nombre entier.';
  }
  return { kind: draft.kind, days: days ?? 0, time: draft.time };
}

/**
 * "Modèles de messages" (F007, F016; ADR-0021, ADR-0023): every email and SMS of the site, when
 * it is sent, its texts in French and English with variables, versions, and the owners' own
 * templates.
 */
@Component({
  selector: 'app-templates-page',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [DatePipe, RouterLink, HlmButtonImports, RichTextEditor],
  template: `
    <section class="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-8">
      <div>
        <a routerLink="/admin" class="text-sm text-muted-foreground hover:underline">
          ← Espace administrateur
        </a>
        <h1 class="text-2xl font-semibold">Modèles de messages</h1>
        <p class="mt-1 text-sm text-muted-foreground">
          Les e-mails et SMS du site : automatiques, programmés avant l'arrivée ou après le départ,
          ou envoyés à la main depuis une réservation. Un texte vide n'est pas envoyé ; en anglais,
          un texte vide est remplacé par le français.
        </p>
      </div>
      @if (loadError()) {
        <p class="text-destructive" role="alert">Impossible de charger les modèles.</p>
      }
      @if (errors().length > 0) {
        <ul class="list-inside list-disc text-sm text-destructive" role="alert">
          @for (error of errors(); track error) {
            <li>{{ error }}</li>
          }
        </ul>
      }

      <div class="grid gap-6 md:grid-cols-[16rem_1fr]">
        <nav class="flex flex-col gap-1" aria-label="Modèles">
          @for (template of templates(); track template.code) {
            <button
              type="button"
              class="rounded-md border px-3 py-2 text-left text-sm hover:bg-muted"
              [class.border-primary]="template.code === key()?.code"
              [class.bg-primary/10]="template.code === key()?.code"
              [attr.aria-current]="template.code === key()?.code ? 'true' : null"
              [attr.data-template]="template.code"
              (click)="open(template.code, 'email', 'fr')"
            >
              <span class="block font-medium">{{ template.name }}</span>
              <span class="block text-xs text-muted-foreground">
                {{ template.recipient === 'guest' ? 'Voyageur' : 'Propriétaires' }} ·
                {{ describe(template.moment) }}
                @if (!template.active) {
                  · <span class="text-amber-900">désactivé</span>
                }
              </span>
            </button>
          }
          <button
            hlmBtn
            variant="outline"
            size="sm"
            type="button"
            class="mt-2"
            (click)="creating.set(!creating())"
          >
            Nouveau modèle
          </button>
        </nav>

        <div class="flex flex-col gap-5">
          @if (creating()) {
            <form
              class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
              aria-label="Nouveau modèle"
              (submit)="$event.preventDefault(); create(newName.value, newRecipient.value)"
            >
              <h2 class="text-lg font-semibold">Nouveau modèle</h2>
              <label class="flex flex-col gap-1">
                Nom
                <input #newName class="h-9 rounded-md border border-input px-2" name="newName" />
              </label>
              <label class="flex flex-col gap-1">
                Destinataire
                <select
                  #newRecipient
                  class="h-9 w-48 rounded-md border border-input px-2"
                  name="newRecipient"
                >
                  <option value="guest">Le voyageur</option>
                  <option value="owners">Les propriétaires</option>
                </select>
              </label>
              <div class="flex flex-wrap items-end gap-3">
                <label class="flex flex-col gap-1">
                  Envoi
                  <select
                    #newKind
                    class="h-9 rounded-md border border-input px-2"
                    name="newKind"
                    (change)="
                      newMoment.set({
                        kind: $any(newKind.value),
                        days: newMoment().days,
                        time: newMoment().time,
                      })
                    "
                  >
                    <option
                      value="before_arrival"
                      [selected]="newMoment().kind === 'before_arrival'"
                    >
                      Avant l'arrivée
                    </option>
                    <option
                      value="after_departure"
                      [selected]="newMoment().kind === 'after_departure'"
                    >
                      Après le départ
                    </option>
                    <option value="manual" [selected]="newMoment().kind === 'manual'">
                      À la main (voyageur seulement)
                    </option>
                  </select>
                </label>
                @if (newMoment().kind !== 'manual') {
                  <label class="flex flex-col gap-1">
                    Jours
                    <input
                      #newDays
                      class="h-9 w-20 rounded-md border border-input px-2 text-right"
                      inputmode="numeric"
                      name="newDays"
                      [value]="newMoment().days"
                      (input)="
                        newMoment.set({
                          kind: newMoment().kind,
                          days: +newDays.value,
                          time: newMoment().time,
                        })
                      "
                    />
                  </label>
                  <label class="flex flex-col gap-1">
                    à
                    <select
                      #newTime
                      class="h-9 w-28 rounded-md border border-input px-2"
                      name="newTime"
                      (change)="
                        newMoment.set({
                          kind: newMoment().kind,
                          days: newMoment().days,
                          time: +newTime.value,
                        })
                      "
                    >
                      @for (minutes of times; track minutes) {
                        <option [value]="minutes" [selected]="minutes === newMoment().time">
                          {{ clockText(minutes) }}
                        </option>
                      }
                    </select>
                  </label>
                }
              </div>
              <div>
                <button hlmBtn type="submit" [disabled]="busy()">Créer le modèle</button>
              </div>
            </form>
          }

          @if (current(); as t) {
            @if (key(); as k) {
              <form
                class="flex flex-col gap-3 rounded-lg border p-4 text-sm"
                aria-label="Réglages du modèle"
                (submit)="$event.preventDefault(); saveSettings(t)"
              >
                <h2 class="text-lg font-semibold">{{ t.name }}</h2>
                @if (settings(); as s) {
                  @if (!t.system) {
                    <label class="flex flex-col gap-1">
                      Nom
                      <input
                        #name
                        class="h-9 rounded-md border border-input px-2"
                        name="name"
                        [value]="s.name"
                        (input)="patchSettings({ name: name.value })"
                      />
                    </label>
                  }
                  @if ((t.moment.kind !== 'event' && t.moment.kind !== 'manual') || !t.system) {
                    <div class="flex flex-wrap items-end gap-3">
                      @if (!t.system) {
                        <label class="flex flex-col gap-1">
                          Envoi
                          <select
                            #kind
                            class="h-9 rounded-md border border-input px-2"
                            name="kind"
                            (change)="patchSettings({ kind: $any(kind.value) })"
                          >
                            @for (choice of kinds(t.recipient); track choice.value) {
                              <option [value]="choice.value" [selected]="choice.value === s.kind">
                                {{ choice.label }}
                              </option>
                            }
                          </select>
                        </label>
                      }
                      @if (s.kind === 'before_arrival' || s.kind === 'after_departure') {
                        <label class="flex flex-col gap-1">
                          {{
                            s.kind === 'before_arrival'
                              ? "Jours avant l'arrivée"
                              : 'Jours après le départ'
                          }}
                          <input
                            #days
                            class="h-9 w-20 rounded-md border border-input px-2 text-right"
                            inputmode="numeric"
                            name="days"
                            [value]="s.days"
                            (input)="patchSettings({ days: days.value })"
                          />
                        </label>
                        <label class="flex flex-col gap-1">
                          à
                          <select
                            #time
                            class="h-9 w-28 rounded-md border border-input px-2"
                            name="time"
                            (change)="patchSettings({ time: +time.value })"
                          >
                            @for (minutes of times; track minutes) {
                              <option [value]="minutes" [selected]="minutes === s.time">
                                {{ clockText(minutes) }}
                              </option>
                            }
                          </select>
                        </label>
                      }
                    </div>
                  } @else {
                    <p class="text-muted-foreground">{{ describe(t.moment) }}.</p>
                  }
                  <label class="flex items-center gap-2">
                    <input
                      type="checkbox"
                      name="active"
                      [checked]="s.active"
                      (change)="patchSettings({ active: !s.active })"
                    />
                    Modèle activé
                  </label>
                  <div class="flex flex-wrap gap-2">
                    <button hlmBtn size="sm" type="submit" [disabled]="busy() || !settingsDirty()">
                      Valider les réglages
                    </button>
                    @if (!t.system) {
                      <button
                        hlmBtn
                        size="sm"
                        variant="destructive"
                        type="button"
                        (click)="remove(t)"
                      >
                        Supprimer le modèle
                      </button>
                    }
                  </div>
                }
              </form>

              <div class="flex flex-wrap gap-4 text-sm">
                <div class="flex gap-1" role="group" aria-label="Canal">
                  @for (channel of usableChannels(); track channel.value) {
                    <button
                      hlmBtn
                      size="sm"
                      type="button"
                      [variant]="channel.value === k.channel ? 'default' : 'outline'"
                      [attr.aria-pressed]="channel.value === k.channel"
                      (click)="open(k.code, channel.value, k.lang)"
                    >
                      {{ channel.label }}
                    </button>
                  }
                </div>
                @if (t.recipient === 'guest') {
                  <div class="flex gap-1" role="group" aria-label="Langue">
                    @for (lang of langs; track lang.value) {
                      <button
                        hlmBtn
                        size="sm"
                        type="button"
                        [variant]="lang.value === k.lang ? 'default' : 'outline'"
                        [attr.aria-pressed]="lang.value === k.lang"
                        (click)="open(k.code, k.channel, lang.value)"
                      >
                        {{ lang.label }}
                      </button>
                    }
                  </div>
                }
              </div>

              @if (draft(); as d) {
                <form class="flex flex-col gap-4" (submit)="$event.preventDefault(); save()">
                  <div class="flex flex-wrap gap-1" aria-label="Insérer une variable" role="group">
                    @for (variable of t.variables; track variable.name) {
                      <button
                        type="button"
                        class="rounded border px-2 py-1 text-xs hover:bg-muted"
                        [title]="code(variable.name)"
                        (click)="insert(variable.name)"
                      >
                        {{ variable.label }}
                      </button>
                    }
                  </div>

                  @if (k.channel === 'email') {
                    <label class="flex flex-col gap-1 text-sm">
                      Objet
                      <input
                        #subject
                        class="h-9 rounded-md border border-input px-2"
                        name="subject"
                        [value]="d.subject"
                        (focus)="target.set('subject')"
                        (input)="patch({ subject: subject.value })"
                      />
                    </label>
                    <div class="flex flex-col gap-1 text-sm" (focusin)="target.set('body')">
                      <span>Texte</span>
                      <app-rich-text-editor
                        #editor
                        label="Texte de l'e-mail"
                        [value]="d.body"
                        (valueChange)="patch({ body: $event })"
                      />
                    </div>
                  } @else {
                    <label class="flex flex-col gap-1 text-sm">
                      Texte du SMS
                      <textarea
                        #sms
                        class="min-h-28 rounded-md border border-input p-2"
                        name="sms"
                        [value]="d.body"
                        (input)="patch({ body: sms.value })"
                      ></textarea>
                    </label>
                    <p
                      class="text-sm"
                      data-testid="sms-count"
                      [class.text-amber-900]="count().segments > 2"
                    >
                      {{ count().length }} caractères · {{ count().segments }} SMS{{
                        count().unicode ? ' (caractères spéciaux : 70 par SMS)' : ''
                      }}
                      @if (count().segments > 2) {
                        — plus de 2 SMS : pensez à raccourcir (les variables allongent le texte).
                      }
                    </p>
                  }

                  <div class="flex flex-wrap items-center gap-3">
                    <button hlmBtn type="submit" [disabled]="busy() || !dirty()">Valider</button>
                    @if (dirty()) {
                      <button hlmBtn variant="outline" type="button" (click)="reset()">
                        Annuler
                      </button>
                      <span class="text-xs text-amber-900">Modifications non enregistrées</span>
                    } @else if (saved()) {
                      <span class="text-sm text-muted-foreground" role="status">
                        Modèle enregistré.
                      </span>
                    }
                    <button hlmBtn variant="outline" type="button" (click)="showPreview()">
                      Aperçu
                    </button>
                    @if (t.system && changed()) {
                      <button hlmBtn variant="ghost" type="button" (click)="restore()">
                        Rétablir le texte d'origine
                      </button>
                    }
                  </div>
                </form>
              }

              <details class="rounded-lg border p-3 text-sm" (toggle)="loadVersions()">
                <summary class="cursor-pointer font-semibold">Versions précédentes</summary>
                <ul class="mt-2 flex flex-col gap-2" data-testid="versions">
                  @for (version of versions(); track version.id) {
                    <li class="flex flex-wrap items-center gap-2">
                      <span>
                        Remplacée le {{ version.saved_at | date: 'dd/MM/yyyy HH:mm' }} ({{
                          version.author ?? 'compte supprimé'
                        }}) :
                        <span class="text-muted-foreground">{{ excerpt(version) }}</span>
                      </span>
                      <button
                        hlmBtn
                        variant="outline"
                        size="sm"
                        type="button"
                        (click)="restoreVersion(version)"
                      >
                        Revenir à cette version
                      </button>
                    </li>
                  } @empty {
                    <li class="text-muted-foreground">Aucune version précédente.</li>
                  }
                </ul>
              </details>

              @if (preview(); as p) {
                <section class="flex flex-col gap-2 rounded-lg border p-4" data-testid="preview">
                  <h2 class="font-semibold">Aperçu avec une réservation d'exemple</h2>
                  @if (p.subject) {
                    <p class="text-sm"><span class="font-medium">Objet :</span> {{ p.subject }}</p>
                  }
                  @if (previewHtml(); as html) {
                    <iframe
                      class="h-[32rem] w-full rounded border"
                      title="Aperçu de l'e-mail"
                      sandbox=""
                      [srcdoc]="html"
                    ></iframe>
                  } @else {
                    <p class="rounded bg-muted p-3 text-sm whitespace-pre-line">{{ p.text }}</p>
                  }
                </section>
              }
            }
          }
        </div>
      </div>
    </section>
  `,
})
export class TemplatesPage {
  private readonly api = inject(TemplatesApi);
  private readonly sanitizer = inject(DomSanitizer);
  private readonly editor = viewChild<RichTextEditor>('editor');

  protected readonly channels: readonly { value: TemplateChannel; label: string }[] = [
    { value: 'email', label: 'E-mail' },
    { value: 'sms', label: 'SMS' },
  ];
  protected readonly langs: readonly { value: TemplateLang; label: string }[] = [
    { value: 'fr', label: 'Français' },
    { value: 'en', label: 'Anglais' },
  ];
  protected readonly times = TIMES;
  protected readonly clockText = clock;
  protected readonly describe = describeMoment;

  protected readonly templates = signal<MessageTemplate[]>([]);
  protected readonly key = signal<TextKey | null>(null);
  protected readonly draft = signal<Draft | null>(null);
  protected readonly settings = signal<SettingsDraft | null>(null);
  protected readonly versions = signal<TemplateVersion[]>([]);
  protected readonly loadError = signal(false);
  protected readonly busy = signal(false);
  protected readonly saved = signal(false);
  protected readonly errors = signal<string[]>([]);
  protected readonly preview = signal<Preview | null>(null);
  protected readonly creating = signal(false);
  protected readonly newMoment = signal<Moment>({ kind: 'before_arrival', days: 1, time: 600 });
  /** Where a variable button inserts: the subject or the body. */
  protected readonly target = signal<'subject' | 'body'>('body');

  protected readonly current = computed(() =>
    this.templates().find((template) => template.code === this.key()?.code),
  );
  private readonly text = computed(() => {
    const key = this.key();
    return this.current()?.texts.find(
      (text) => text.channel === key?.channel && text.lang === key?.lang,
    );
  });
  /** Some templates have no SMS, such as the acknowledgement of a contact message (F017). */
  protected readonly usableChannels = computed(() =>
    this.channels.filter((channel) =>
      this.current()?.texts.some((text) => text.channel === channel.value),
    ),
  );
  protected readonly changed = computed(() => this.text()?.changed ?? false);
  protected readonly dirty = computed(() => {
    const text = this.text();
    const draft = this.draft();
    return !!text && !!draft && (text.subject !== draft.subject || text.body !== draft.body);
  });
  protected readonly settingsDirty = computed(() => {
    const template = this.current();
    const settings = this.settings();
    return (
      !!template && !!settings && JSON.stringify(settingsOf(template)) !== JSON.stringify(settings)
    );
  });
  protected readonly count = computed(() => smsCount(this.draft()?.body ?? ''));
  protected readonly previewHtml = computed<SafeHtml | null>(() => {
    const html = this.preview()?.html;
    // Our own API's output, shown in a sandboxed frame without scripts.
    return html ? this.sanitizer.bypassSecurityTrustHtml(html) : null;
  });

  constructor() {
    void this.load();
  }

  protected kinds(recipient: Recipient): { value: MomentKind; label: string }[] {
    const kinds: { value: MomentKind; label: string }[] = [
      { value: 'before_arrival', label: "Avant l'arrivée" },
      { value: 'after_departure', label: 'Après le départ' },
    ];
    return recipient === 'guest' ? [...kinds, { value: 'manual', label: 'À la main' }] : kinds;
  }

  protected open(code: string, channel: TemplateChannel, lang: TemplateLang): void {
    if (this.dirty() && !confirm('Abandonner les modifications non enregistrées ?')) {
      return;
    }
    const template = this.templates().find((candidate) => candidate.code === code);
    const usable: TemplateLang = template?.recipient === 'owners' ? 'fr' : lang;
    const sameTemplate = this.key()?.code === code;
    this.key.set({ code, channel, lang: usable });
    this.target.set('body');
    this.preview.set(null);
    this.errors.set([]);
    this.saved.set(false);
    this.versions.set([]);
    if (!sameTemplate && template) {
      this.settings.set(settingsOf(template));
    }
    this.reset();
  }

  protected patch(changes: Partial<Draft>): void {
    this.draft.update((draft) => (draft ? { ...draft, ...changes } : draft));
    this.saved.set(false);
  }

  protected patchSettings(changes: Partial<SettingsDraft>): void {
    this.settings.update((settings) => (settings ? { ...settings, ...changes } : settings));
  }

  protected reset(): void {
    const text = this.text();
    this.draft.set(text ? { subject: text.subject, body: text.body } : null);
    this.errors.set([]);
  }

  /** How a variable is written in a template. */
  protected code(name: string): string {
    return `{{ ${name} }}`;
  }

  protected excerpt(version: TemplateVersion): string {
    const text = (version.subject ? `${version.subject} — ` : '') + version.body;
    const plain = text
      .replace(/<[^>]*>/g, ' ')
      .replace(/\s+/g, ' ')
      .trim();
    return plain.length > 90 ? `${plain.slice(0, 90)}…` : plain || '(vide)';
  }

  protected insert(name: string): void {
    const variable = this.code(name);
    const key = this.key();
    const draft = this.draft();
    if (!key || !draft) {
      return;
    }
    if (key.channel === 'sms') {
      this.patch({
        body: draft.body + (draft.body.endsWith(' ') || !draft.body ? '' : ' ') + variable,
      });
    } else if (this.target() === 'subject') {
      this.patch({ subject: `${draft.subject} ${variable}`.trim() });
    } else {
      this.editor()?.insertText(variable);
    }
  }

  protected async save(): Promise<void> {
    const key = this.key();
    const draft = this.draft();
    if (!key || !draft) {
      return;
    }
    if (await this.act(() => firstValueFrom(this.api.save(key, draft.subject, draft.body)))) {
      this.reset();
      this.saved.set(true);
      this.versions.set([]);
    }
  }

  protected async saveSettings(template: MessageTemplate): Promise<void> {
    const settings = this.settings();
    if (!settings) {
      return;
    }
    const moment = momentFrom(settings);
    if (typeof moment === 'string') {
      this.errors.set([moment]);
      return;
    }
    if (
      await this.act(() =>
        firstValueFrom(
          this.api.update(template.code, {
            name: settings.name,
            moment,
            active: settings.active,
          }),
        ),
      )
    ) {
      const updated = this.current();
      if (updated) {
        this.settings.set(settingsOf(updated));
      }
    }
  }

  protected async create(name: string, recipient: string): Promise<void> {
    let code = '';
    const created = await this.act(async () => {
      code = (
        await firstValueFrom(
          this.api.create({
            name,
            recipient: recipient as Recipient,
            moment: this.newMoment(),
            active: true,
          }),
        )
      ).code;
    });
    if (created) {
      this.creating.set(false);
      this.key.set(null);
      this.open(code, 'email', 'fr');
    }
  }

  protected async remove(template: MessageTemplate): Promise<void> {
    if (
      !confirm(
        `Supprimer le modèle « ${template.name} » ? Les messages déjà envoyés restent dans le journal.`,
      )
    ) {
      return;
    }
    if (await this.act(() => firstValueFrom(this.api.delete(template.code)))) {
      this.key.set(null);
      this.draft.set(null);
      this.settings.set(null);
    }
  }

  protected async restore(): Promise<void> {
    const key = this.key();
    if (!key || !confirm("Remettre le texte d'origine de ce modèle ?")) {
      return;
    }
    if (await this.act(() => firstValueFrom(this.api.restore(key)))) {
      this.reset();
      this.versions.set([]);
    }
  }

  protected async loadVersions(): Promise<void> {
    const key = this.key();
    if (key) {
      try {
        this.versions.set(await firstValueFrom(this.api.versions(key)));
      } catch {
        this.versions.set([]);
      }
    }
  }

  protected async restoreVersion(version: TemplateVersion): Promise<void> {
    if (!confirm('Revenir à cette version ? Le texte actuel sera gardé dans les versions.')) {
      return;
    }
    if (await this.act(() => firstValueFrom(this.api.restoreVersion(version.id)))) {
      this.reset();
      await this.loadVersions();
    }
  }

  protected async showPreview(): Promise<void> {
    const key = this.key();
    const draft = this.draft();
    if (!key || !draft) {
      return;
    }
    this.errors.set([]);
    try {
      this.preview.set(await firstValueFrom(this.api.preview(key, draft.subject, draft.body)));
    } catch (error) {
      this.preview.set(null);
      this.errors.set(messages(error));
    }
  }

  /** Runs a change, then reloads; false if it was refused. */
  private async act(change: () => Promise<unknown>): Promise<boolean> {
    this.busy.set(true);
    this.errors.set([]);
    try {
      await change();
      await this.load();
      return true;
    } catch (error) {
      this.errors.set(messages(error));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  private async load(): Promise<void> {
    try {
      this.templates.set(await firstValueFrom(this.api.list()));
      this.loadError.set(false);
      if (!this.key() && this.templates().length > 0) {
        this.open(this.templates()[0].code, 'email', 'fr');
      }
    } catch {
      this.loadError.set(true);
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
