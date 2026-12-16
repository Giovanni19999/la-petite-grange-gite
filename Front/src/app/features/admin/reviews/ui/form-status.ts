import { ChangeDetectionStrategy, Component, input, signal } from '@angular/core';

import { refusals } from '../data-access/reviews-admin.api';

/** State of a form with its own "Valider": running, refused with the reasons, or saved. */
export class FormState {
  readonly busy = signal(false);
  readonly saved = signal(false);
  readonly errors = signal<readonly string[]>([]);

  /** Runs a change; false if it was refused. */
  async run(change: () => Promise<unknown>): Promise<boolean> {
    this.busy.set(true);
    this.saved.set(false);
    this.errors.set([]);
    try {
      await change();
      this.saved.set(true);
      return true;
    } catch (error) {
      this.errors.set(refusals(error));
      return false;
    } finally {
      this.busy.set(false);
    }
  }

  /** Mistakes found before asking the API. */
  refuse(errors: readonly string[]): void {
    this.saved.set(false);
    this.errors.set(errors);
  }
}

/** Result of a form, next to its button. */
@Component({
  selector: 'app-form-status',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    @if (state().errors().length > 0) {
      <ul class="list-inside list-disc text-destructive" role="alert">
        @for (error of state().errors(); track error) {
          <li>{{ error }}</li>
        }
      </ul>
    } @else if (state().saved()) {
      <span class="text-muted-foreground" role="status">{{ savedText() }}</span>
    }
  `,
})
export class FormStatus {
  readonly state = input.required<FormState>();
  readonly savedText = input('Enregistré.');
}
