import { DOCUMENT } from '@angular/common';
import { HttpClient } from '@angular/common/http';
import { Injectable, inject, signal } from '@angular/core';
import { firstValueFrom } from 'rxjs';

import { ORIGINAL_THEME, Theme, themeOf, themeStyle } from './themes';

/**
 * Published theme (F020, ADR-0028): read at start-up, on the server and in the browser, and
 * written on `<html>` so that the server-rendered page already has its colours.
 */
@Injectable({ providedIn: 'root' })
export class PublishedTheme {
  private readonly http = inject(HttpClient);
  private readonly document = inject(DOCUMENT);

  readonly theme = signal<Theme>(ORIGINAL_THEME);

  /** Reads the published theme; the original one if the API does not answer. */
  async load(): Promise<void> {
    try {
      const { theme } = await firstValueFrom(this.http.get<{ theme: string }>('/api/appearance'));
      this.apply(themeOf(theme));
    } catch {
      this.apply(ORIGINAL_THEME);
    }
  }

  /** Writes the variables and the class of a theme on `<html>`. */
  apply(theme: Theme): void {
    const root = this.document.documentElement;
    root.setAttribute('style', themeStyle(theme));
    Array.from(root.classList)
      .filter((name) => name.startsWith('theme-'))
      .forEach((name) => root.classList.remove(name));
    root.classList.add(`theme-${theme.code}`);
    this.theme.set(theme);
  }
}
