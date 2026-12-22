import { CanDeactivateFn, Routes } from '@angular/router';

import { authGuard } from '../../core/auth/auth.guard';
import type { PageEditorPage } from './pages/editor/page-editor.page';

/** Leaving the page editor saves what is pending and asks before losing changes (F023). */
const leaveEditor: CanDeactivateFn<PageEditorPage> = (editor) => editor.canLeave();

/** Admin area, loaded lazily. Every page except the login page requires a session (F001). */
export const adminRoutes: Routes = [
  {
    path: 'connexion',
    title: 'Connexion - La Petite Grange',
    loadComponent: () => import('./login/login.page').then((m) => m.LoginPage),
  },
  {
    path: '',
    canActivate: [authGuard],
    children: [
      {
        path: '',
        pathMatch: 'full',
        title: 'Administration - La Petite Grange',
        loadComponent: () => import('./dashboard/dashboard.page').then((m) => m.DashboardPage),
      },
      {
        path: 'pages',
        title: 'Pages du site - La Petite Grange',
        loadComponent: () =>
          import('./pages/pages-list/pages-list.page').then((m) => m.PagesListPage),
      },
      {
        path: 'fermetures',
        title: 'Fermetures - La Petite Grange',
        loadComponent: () => import('./closures/closures.page').then((m) => m.ClosuresPage),
      },
      {
        path: 'tarifs',
        title: 'Tarifs - La Petite Grange',
        loadComponent: () => import('./prices/prices.page').then((m) => m.PricesPage),
      },
      {
        path: 'promotions',
        title: 'Promotions et options - La Petite Grange',
        loadComponent: () => import('./offers/offers.page').then((m) => m.OffersPage),
      },
      {
        path: 'regles',
        title: 'Règles du gîte - La Petite Grange',
        loadComponent: () => import('./house-rules/house-rules.page').then((m) => m.HouseRulesPage),
      },
      {
        path: 'taxe-de-sejour',
        title: 'Taxe de séjour - La Petite Grange',
        loadComponent: () => import('./tourist-tax/tourist-tax.page').then((m) => m.TouristTaxPage),
      },
      {
        path: 'messages',
        title: 'Envoi des messages - La Petite Grange',
        loadComponent: () => import('./messaging/messaging.page').then((m) => m.MessagingPage),
      },
      {
        path: 'reservations',
        title: 'Réservations - La Petite Grange',
        loadComponent: () =>
          import('./bookings/bookings-list.page').then((m) => m.BookingsListPage),
      },
      {
        path: 'reservations/:id',
        title: 'Réservation - La Petite Grange',
        loadComponent: () =>
          import('./bookings/booking-detail.page').then((m) => m.BookingDetailPage),
      },
      {
        path: 'calendriers',
        title: 'Calendriers iCal - La Petite Grange',
        loadComponent: () => import('./ical/ical.page').then((m) => m.IcalPage),
      },
      {
        path: 'plateformes',
        title: 'Plateformes - La Petite Grange',
        loadComponent: () => import('./channels/channels.page').then((m) => m.ChannelsPage),
      },
      {
        path: 'apparence',
        title: 'Apparence - La Petite Grange',
        loadComponent: () => import('./appearance/appearance.page').then((m) => m.AppearancePage),
      },
      {
        path: 'referencement',
        title: 'Référencement - La Petite Grange',
        loadComponent: () => import('./seo/seo.page').then((m) => m.SeoPage),
      },
      {
        path: 'factures',
        title: 'Factures et TVA - La Petite Grange',
        loadComponent: () => import('./invoices/invoices.page').then((m) => m.InvoicesPage),
      },
      {
        path: 'statistiques',
        title: 'Statistiques - La Petite Grange',
        loadComponent: () => import('./statistics/statistics.page').then((m) => m.StatisticsPage),
      },
      {
        path: 'messages-recus',
        title: 'Messages reçus - La Petite Grange',
        loadComponent: () =>
          import('./contact/contact-messages.page').then((m) => m.ContactMessagesPage),
      },
      {
        path: 'avis',
        title: 'Avis - La Petite Grange',
        loadComponent: () => import('./reviews/reviews.page').then((m) => m.ReviewsPage),
      },
      {
        path: 'modeles',
        title: 'Modèles de messages - La Petite Grange',
        loadComponent: () => import('./templates/templates.page').then((m) => m.TemplatesPage),
      },
      {
        path: 'medias',
        title: 'Médiathèque - La Petite Grange',
        loadComponent: () => import('./media/media-library.page').then((m) => m.MediaLibraryPage),
      },
      {
        path: 'pages/:id',
        title: 'Modifier la page - La Petite Grange',
        canDeactivate: [leaveEditor],
        loadComponent: () =>
          import('./pages/editor/page-editor.page').then((m) => m.PageEditorPage),
      },
    ],
  },
];
