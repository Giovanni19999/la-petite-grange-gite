import { ChangeDetectionStrategy, Component, computed, input, signal } from '@angular/core';

import { formatMonth } from '../../../../shared/dates/dates';
import { MonthFigures } from '../data-access/statistics.api';

/** Two grid lines above the baseline, at round numbers: 0, half, top. */
export function scaleTop(highest: number): number {
  if (highest <= 0) {
    return 0;
  }
  const unit = 10 ** Math.floor(Math.log10(highest));
  return [1, 2, 4, 5, 6, 8, 10].map((step) => step * unit).find((top) => top >= highest)!;
}

/**
 * Columns per month (F018): the period in the main colour, the year before in grey beside it.
 * Every value is also in the tooltip of its month and in the table of the page.
 */
@Component({
  selector: 'app-month-chart',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'block min-w-0' },
  template: `
    <figure class="flex min-w-0 flex-col gap-3 rounded-lg border p-4">
      <figcaption class="flex flex-wrap items-baseline justify-between gap-2">
        <strong class="font-semibold">{{ heading() }}</strong>
        @if (previous()) {
          <span class="flex gap-4 text-xs text-muted-foreground" data-testid="legend">
            <span class="flex items-center gap-1.5">
              <span class="size-2.5 rounded-sm bg-primary"></span>Période choisie
            </span>
            <span class="flex items-center gap-1.5">
              <span class="size-2.5 rounded-sm bg-muted-foreground/50"></span>Un an avant
            </span>
          </span>
        }
      </figcaption>
      <p class="min-h-5 text-sm" aria-live="polite" data-testid="readout">
        @if (bars()[active()]; as bar) {
          <strong>{{ bar.now }}</strong>
          <span class="text-muted-foreground">
            en {{ bar.name }}{{ bar.before === null ? '' : ', ' + bar.before + ' un an avant' }}
          </span>
        } @else {
          <span class="text-muted-foreground">Touchez un mois pour lire ses chiffres.</span>
        }
      </p>
      <div class="flex gap-2">
        <div
          class="flex h-44 flex-col justify-between text-right text-xs text-muted-foreground tabular-nums"
          aria-hidden="true"
        >
          @for (tick of ticks(); track $index) {
            <span class="-my-2">{{ tick }}</span>
          }
        </div>
        <div class="min-w-0 flex-1 overflow-x-auto pb-2">
          <div class="relative flex min-w-full" [style.width.rem]="bars().length * 2">
            <div
              class="absolute inset-x-0 top-0 flex h-44 flex-col justify-between"
              aria-hidden="true"
            >
              <span class="border-t"></span><span class="border-t"></span
              ><span class="border-t border-muted-foreground/50"></span>
            </div>
            @for (bar of bars(); track bar.key; let index = $index) {
              <button
                type="button"
                class="relative flex min-w-8 flex-1 flex-col items-center gap-1 rounded-sm hover:bg-muted/60 focus-visible:bg-muted/60"
                [attr.aria-label]="
                  bar.name +
                  ' : ' +
                  bar.now +
                  (bar.before === null ? '' : ', un an avant ' + bar.before)
                "
                [attr.data-month]="bar.key"
                (pointerenter)="active.set(index)"
                (focus)="active.set(index)"
                (click)="active.set(index)"
              >
                <span class="flex h-44 w-full items-end justify-center gap-0.5 px-1">
                  <span
                    class="max-w-6 flex-1 rounded-t bg-primary"
                    [style.height.%]="bar.height"
                  ></span>
                  @if (bar.before !== null) {
                    <span
                      class="max-w-6 flex-1 rounded-t bg-muted-foreground/50"
                      [style.height.%]="bar.beforeHeight"
                    ></span>
                  }
                </span>
                <span class="text-center text-xs whitespace-nowrap text-muted-foreground">
                  {{ bar.short }}
                  @if (bar.year) {
                    <span class="block">{{ bar.year }}</span>
                  }
                </span>
              </button>
            }
          </div>
        </div>
      </div>
    </figure>
  `,
})
export class MonthChart {
  readonly heading = input.required<string>();
  readonly months = input.required<MonthFigures[]>();
  readonly previous = input<MonthFigures[] | null>(null);
  readonly value = input.required<(month: MonthFigures) => number>();
  readonly format = input.required<(value: number) => string>();
  /** Top of the axis when it has a natural end (100 %). */
  readonly full = input<number | null>(null);

  protected readonly active = signal(-1);

  private readonly top = computed(
    () =>
      this.full() ??
      scaleTop(Math.max(0, ...[...this.months(), ...(this.previous() ?? [])].map(this.value()))),
  );

  protected readonly ticks = computed(() =>
    this.top() === 0
      ? [' ', ' ', this.format()(0)]
      : [this.top(), this.top() / 2, 0].map((tick) => this.format()(tick)),
  );

  protected readonly bars = computed(() => {
    const height = (value: number) => (this.top() === 0 ? 0 : (value * 100) / this.top());
    return this.months().map((month, index) => {
      const [year, number] = month.from.split('-').map(Number);
      const before = this.previous()?.[index];
      const [now, earlier] = [this.value()(month), before ? this.value()(before) : null];
      return {
        key: month.from,
        name: formatMonth(year, number - 1),
        short: new Date(Date.UTC(year, number - 1, 1)).toLocaleDateString('fr-FR', {
          month: 'short',
          timeZone: 'UTC',
        }),
        year: index === 0 || number === 1 ? year : null,
        now: this.format()(now),
        height: height(now),
        before: earlier === null ? null : this.format()(earlier),
        beforeHeight: earlier === null ? 0 : height(earlier),
      };
    });
  });
}
