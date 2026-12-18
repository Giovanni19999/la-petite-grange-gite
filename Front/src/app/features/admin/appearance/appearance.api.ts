import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { ThemeCode } from '../../../shared/theme/themes';

/** Appearance API (F020): owners only. */
@Injectable({ providedIn: 'root' })
export class AppearanceApi {
  private readonly http = inject(HttpClient);

  publish(theme: ThemeCode): Observable<void> {
    return this.http.put<void>('/api/admin/appearance', { theme });
  }
}
