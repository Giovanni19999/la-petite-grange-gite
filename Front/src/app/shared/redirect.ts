import { DOCUMENT, Injectable, inject } from '@angular/core';

/** Leaves the site for another one, such as the payment page (F027). */
@Injectable({ providedIn: 'root' })
export class Redirect {
  private readonly document = inject(DOCUMENT);

  to(url: string): void {
    this.document.location.assign(url);
  }
}
