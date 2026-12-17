import {
  ChangeDetectionStrategy,
  Component,
  effect,
  inject,
  input,
  output,
  signal,
} from '@angular/core';
import { firstValueFrom } from 'rxjs';

import { euros } from '../../prices/data-access/price-math';
import { TaxStay, TouristTaxApi, taxState } from '../data-access/tourist-tax.api';
import { StayTaxForm } from './stay-tax-form';

/** Tourist tax of a direct booking, on its screen (F011). */
@Component({
  selector: 'app-booking-tax',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [StayTaxForm],
  template: `
    <section class="flex flex-col gap-3 rounded-lg border p-4" data-testid="tourist-tax">
      <h2 class="font-semibold">Taxe de séjour (payée à l'arrivée)</h2>
      @if (stay(); as s) {
        <p class="text-sm" data-testid="tax-state">
          {{ money(s.due) }} · {{ state(s) }}
          @if (s.receipt && s.missing > 0) {
            · il manque {{ money(s.missing) }}
          }
        </p>
        <app-stay-tax-form [stay]="s" (saved)="reload()" />
        <p class="text-xs text-muted-foreground">
          À part du prix du séjour : elle ne change ni l'acompte, ni le solde, ni les paiements
          notés ci-dessus.
        </p>
      } @else if (failed()) {
        <p class="text-sm text-destructive" role="alert">Impossible de charger la taxe.</p>
      }
    </section>
  `,
})
export class BookingTax {
  private readonly api = inject(TouristTaxApi);

  readonly booking = input.required<number>();
  /** The amount of the tax may have changed. */
  readonly changed = output<void>();

  protected readonly stay = signal<TaxStay | null>(null);
  protected readonly failed = signal(false);
  protected readonly money = euros;
  protected readonly state = taxState;

  constructor() {
    effect(() => void this.load(this.booking()));
  }

  protected async reload(): Promise<void> {
    await this.load(this.booking());
    this.changed.emit();
  }

  private async load(booking: number): Promise<void> {
    try {
      this.stay.set(await firstValueFrom(this.api.stay('direct', booking)));
      this.failed.set(false);
    } catch {
      this.failed.set(true);
    }
  }
}
