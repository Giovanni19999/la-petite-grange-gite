# Accessibility

The public site must be usable by every guest, on a phone first, and the admin by owners who are not developers. The target is **WCAG 2.2 level AA**. No external audit has been made yet: this file says what is done, what is known to be missing, and how to report a barrier.

## What is in place

* **Colours**: every theme offered to the owners is checked by a unit test for a contrast of at least 4.5:1 for every text on its background (ADR-0028); light themes only.
* **Structure**: pages rendered on the server with a real `lang` attribute (`fr` or `en`), one `h1` per page, headings h2–h4 inside the texts, language alternates.
* **Images**: alternative text in French and English for every image of the media library, with a reminder when it is missing (F003).
* **Movement**: carousels stop when hovered, focused or swiped, and do not move at all when the system asks for reduced motion (F024).
* **Keyboard**: interactive components come from spartan/ui (accessibility layer `@spartan-ng/brain`): dialogs, menus, drawers and date pickers keep the focus and work with the keyboard; the publish dialog puts the focus on "Annuler" first.
* **Mobile**: layouts are mobile first; the admin, including the page editor, works on a phone.

## Known limitations

* No audit with a screen reader has been made on the booking path and the admin yet.
* Carousels have no previous / next buttons nor a pause button (the owners' choice, F024); they can be moved by keyboard and by swiping.
* Texts and photos are written by the owners: their quality (alternative texts, headings, link texts) depends on them.
* PDF invoices are not tagged for screen readers (ADR-0029).

## Supported environments

The two latest versions of Chrome, Edge, Firefox and Safari, on desktop and mobile (iOS and Android).

## Reporting a barrier

Open an issue with the [bug report form](https://github.com/Giovanni19999/la-petite-grange-gite/issues/new?template=bug_report.yml) and say which page, which device and which assistive technology (screen reader, zoom, keyboard only…) you used. Guests of the cottage can also use the contact form of the site.
