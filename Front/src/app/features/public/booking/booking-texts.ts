import { IsoDate, parseIso } from '../../../shared/dates/dates';
import { Lang } from '../pages/data-access/pages.models';

/** Texts of the booking and tracking pages (F007), in French and English. */
export const BOOKING_TEXT = {
  fr: {
    title: 'Réserver',
    back: '← Revenir au calendrier',
    stay: 'Votre séjour',
    from: (arrival: string, departure: string) => `Du ${arrival} au ${departure}`,
    guests: (adults: number, children: number) =>
      `${adults} adulte${adults > 1 ? 's' : ''}` +
      (children > 0 ? `, ${children} enfant${children > 1 ? 's' : ''}` : ''),
    nights: (n: number) => (n > 1 ? `${n} nuits` : '1 nuit'),
    promotion: (name: string) => `Promotion « ${name} »`,
    cleaning: 'Ménage',
    total: 'Prix du séjour',
    deposit: 'Acompte, à régler dès la réservation',
    balance: (date: string) => `Solde, à régler avant le ${date}`,
    tax: 'Taxe de séjour, à régler à l’arrivée',
    taxNote: 'La taxe de séjour est calculée au tarif en vigueur pendant votre séjour.',
    vatIncluded: (amount: string) => `dont TVA ${amount}`,
    invoices: 'Vos factures',
    invoiceKinds: { invoice: 'Facture', credit_note: 'Avoir' },
    download: 'Télécharger (PDF)',
    taxReceived: 'Taxe de séjour reçue, merci !',
    taxHow: (methods: string) => `Moyens acceptés à l’arrivée : ${methods}.`,
    taxMethods: {
      especes: 'espèces',
      cheque: 'chèque',
      virement: 'virement',
      lien: 'lien de paiement',
    },
    rules: 'Règles du gîte',
    arrivalFrom: (time: string) => `Arrivée à partir de ${time}`,
    departureBefore: (time: string) => `Départ avant ${time}`,
    capacity: (n: number) => `${n} personnes au maximum`,
    pets: (allowed: boolean) => (allowed ? 'Animaux acceptés' : 'Animaux non acceptés'),
    howToPay: 'Comment payer',
    noOnlinePayment:
      'Pas de paiement en ligne : votre réservation est confirmée tout de suite, vous réglez l’acompte puis le solde comme indiqué ci-dessous.',
    document: 'Le RIB est joint à l’e-mail de confirmation.',
    payTitle: 'Votre paiement',
    allNow: 'Arrivée proche : tout le séjour se règle en une fois',
    choices: {
      card: (amount: string) => `Par carte, maintenant : ${amount}`,
      transfer: (amount: string, due: string) =>
        `Par virement de ${amount}, reçu au plus tard le ${due}`,
      offline: (amount: string) => `Virement, chèque… (hors ligne) : acompte de ${amount}`,
    },
    cardNote: (minutes: number) =>
      `Vous payez sur la page sécurisée de Stripe. Vos dates sont gardées ${minutes} minutes pendant le paiement.`,
    transferNote:
      'Vos dates sont bloquées tout de suite. Les instructions vous sont envoyées par e-mail.',
    goPay: (amount: string) => `Réserver et payer ${amount}`,
    noPayment:
      'Votre arrivée est trop proche pour que le paiement arrive à temps. Écrivez-nous, nous vous répondrons au plus vite.',
    contact: 'Nous contacter pour ces dates',
    held: (time: string) =>
      `Vos dates sont gardées jusqu’à ${time}. La réservation est confirmée dès que le paiement est reçu.`,
    checking:
      'Nous attendons la confirmation de votre paiement. Si vous venez de payer, actualisez la page dans un instant.',
    abandoned: 'Le paiement n’a pas abouti, les dates ont été libérées. Rien ne vous a été débité.',
    bookAgain: 'Choisir à nouveau mes dates',
    transferDue: (amount: string, due: string) =>
      `Virement de ${amount} attendu au plus tard le ${due}.`,
    payCard: (amount: string) => `Payer ${amount} par carte`,
    giveUp: 'Renoncer à ces dates',
    giveUpSure: 'Renoncer au paiement et libérer les dates ?',
    details: 'Vos coordonnées',
    firstName: 'Prénom',
    lastName: 'Nom',
    email: 'E-mail',
    phone: 'Téléphone mobile (format international)',
    street: 'Adresse',
    postcode: 'Code postal',
    town: 'Ville',
    country: 'Pays',
    defaultCountry: 'France',
    arrivalTime: 'Heure d’arrivée prévue',
    message: 'Message aux propriétaires (facultatif)',
    accept: 'J’ai lu et j’accepte les',
    terms: 'conditions de location',
    confirm: 'Confirmer la réservation',
    sending: 'Réservation en cours…',
    closed: 'La réservation en ligne n’est pas encore ouverte. Contactez-nous pour réserver.',
    refused: 'La réservation n’a pas pu être faite :',
    error: 'La réservation n’a pas pu être faite, réessayez plus tard.',
    missingStay: 'Choisissez d’abord vos dates dans le calendrier.',
    tracking: 'Votre réservation',
    confirmed: (reference: string) =>
      `Merci ! Votre réservation ${reference} est confirmée. Un e-mail de confirmation vous a été envoyé.`,
    reference: 'Référence',
    status: {
      en_paiement: 'Paiement en cours',
      paiement_abandonne: 'Paiement non abouti',
      attente_virement: 'Virement attendu',
      confirmee: 'Confirmée, acompte attendu',
      acompte_recu: 'Confirmée, acompte reçu',
      soldee: 'Confirmée, tout est payé',
      annulee: 'Annulée',
    },
    paid: 'Déjà reçu',
    changeTime: 'Changer l’heure d’arrivée',
    timeSaved: 'Heure d’arrivée enregistrée, les propriétaires sont prévenus.',
    tooLate: 'L’heure d’arrivée ne peut plus être changée en ligne : contactez les propriétaires.',
    notFound: 'Réservation introuvable. Vérifiez le lien reçu par e-mail.',
    save: 'Enregistrer',
  },
  en: {
    title: 'Book',
    back: '← Back to the calendar',
    stay: 'Your stay',
    from: (arrival: string, departure: string) => `From ${arrival} to ${departure}`,
    guests: (adults: number, children: number) =>
      `${adults} adult${adults > 1 ? 's' : ''}` +
      (children > 0 ? `, ${children} child${children > 1 ? 'ren' : ''}` : ''),
    nights: (n: number) => (n > 1 ? `${n} nights` : '1 night'),
    promotion: (name: string) => `Offer “${name}”`,
    cleaning: 'Cleaning',
    total: 'Price of the stay',
    deposit: 'Deposit, to pay at booking',
    balance: (date: string) => `Balance, to pay by ${date}`,
    tax: 'Tourist tax, paid on arrival',
    taxNote: 'The tourist tax is charged at the rate in force during your stay.',
    vatIncluded: (amount: string) => `including VAT of ${amount}`,
    invoices: 'Your invoices',
    invoiceKinds: { invoice: 'Invoice', credit_note: 'Credit note' },
    download: 'Download (PDF)',
    taxReceived: 'Tourist tax received, thank you!',
    taxHow: (methods: string) => `Accepted on arrival: ${methods}.`,
    taxMethods: {
      especes: 'cash',
      cheque: 'French cheque',
      virement: 'bank transfer',
      lien: 'payment link',
    },
    rules: 'House rules',
    arrivalFrom: (time: string) => `Arrival from ${time}`,
    departureBefore: (time: string) => `Departure before ${time}`,
    capacity: (n: number) => `${n} guests at most`,
    pets: (allowed: boolean) => (allowed ? 'Pets welcome' : 'No pets'),
    howToPay: 'How to pay',
    noOnlinePayment:
      'No online payment: your booking is confirmed at once, you pay the deposit then the balance as explained below.',
    document: 'The bank details are attached to the confirmation email.',
    payTitle: 'Your payment',
    allNow: 'Arrival soon: the whole stay is paid at once',
    choices: {
      card: (amount: string) => `By card, now: ${amount}`,
      transfer: (amount: string, due: string) =>
        `By bank transfer of ${amount}, received by ${due}`,
      offline: (amount: string) => `Transfer, cheque… (offline): deposit of ${amount}`,
    },
    cardNote: (minutes: number) =>
      `You pay on Stripe’s secure page. Your dates are held for ${minutes} minutes during the payment.`,
    transferNote: 'Your dates are blocked at once. The instructions are sent to you by email.',
    goPay: (amount: string) => `Book and pay ${amount}`,
    noPayment:
      'Your arrival is too soon for a payment to reach us in time. Write to us, we will answer as quickly as we can.',
    contact: 'Contact us about these dates',
    held: (time: string) =>
      `Your dates are held until ${time}. The booking is confirmed as soon as the payment is received.`,
    checking:
      'We are waiting for the confirmation of your payment. If you have just paid, refresh the page in a moment.',
    abandoned:
      'The payment was not completed and the dates were released. You have not been charged.',
    bookAgain: 'Choose my dates again',
    transferDue: (amount: string, due: string) => `Transfer of ${amount} expected by ${due}.`,
    payCard: (amount: string) => `Pay ${amount} by card`,
    giveUp: 'Give up these dates',
    giveUpSure: 'Give up the payment and release the dates?',
    details: 'Your details',
    firstName: 'First name',
    lastName: 'Last name',
    email: 'Email',
    phone: 'Mobile phone (international format)',
    street: 'Address',
    postcode: 'Postcode',
    town: 'Town',
    country: 'Country',
    defaultCountry: '',
    arrivalTime: 'Expected arrival time',
    message: 'Message to the owners (optional)',
    accept: 'I have read and accept the',
    terms: 'rental terms',
    confirm: 'Confirm the booking',
    sending: 'Booking…',
    closed: 'Online booking is not open yet. Please contact us to book.',
    refused: 'The booking could not be made:',
    error: 'The booking could not be made, please try again later.',
    missingStay: 'First choose your dates in the calendar.',
    tracking: 'Your booking',
    confirmed: (reference: string) =>
      `Thank you! Your booking ${reference} is confirmed. A confirmation email has been sent to you.`,
    reference: 'Reference',
    status: {
      en_paiement: 'Payment in progress',
      paiement_abandonne: 'Payment not completed',
      attente_virement: 'Transfer expected',
      confirmee: 'Confirmed, deposit expected',
      acompte_recu: 'Confirmed, deposit received',
      soldee: 'Confirmed, fully paid',
      annulee: 'Cancelled',
    },
    paid: 'Already received',
    changeTime: 'Change the arrival time',
    timeSaved: 'Arrival time saved, the owners are told.',
    tooLate: 'The arrival time can no longer be changed online: please contact the owners.',
    notFound: 'Booking not found. Check the link received by email.',
    save: 'Save',
  },
};

export type BookingText = (typeof BOOKING_TEXT)['fr'];

/** Cents → "260 €" / "€260", with cents when needed. */
export function money(cents: number, lang: Lang): string {
  return new Intl.NumberFormat(lang === 'en' ? 'en-GB' : 'fr-FR', {
    style: 'currency',
    currency: 'EUR',
    minimumFractionDigits: cents % 100 === 0 ? 0 : 2,
  }).format(cents / 100);
}

/** "samedi 10 juillet 2027" / "Saturday 10 July 2027". */
export function longDate(value: IsoDate, lang: Lang): string {
  return new Intl.DateTimeFormat(lang === 'en' ? 'en-GB' : 'fr-FR', {
    timeZone: 'UTC',
    weekday: 'long',
    day: 'numeric',
    month: 'long',
    year: 'numeric',
  }).format(parseIso(value)!);
}

/** Minutes after midnight → "16:00". */
export function clock(minutes: number): string {
  return `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
}
