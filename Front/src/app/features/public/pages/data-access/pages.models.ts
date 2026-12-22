import { ReviewSource } from '../../../../shared/reviews/scores';

/** Language of the public site (ADR-0013). */
export type Lang = 'fr' | 'en';

export type Background = 'background' | 'muted' | 'primary';
export type Spacing = 'small' | 'medium' | 'large';
export type Align = 'left' | 'center' | 'right';

/** An image of the media library, resolved by the API for the page language (F003). */
export interface PublicImage {
  id: number;
  width: number;
  height: number;
  /** WebP versions, ascending widths. */
  sources: { width: number; url: string }[];
  alt: string;
  caption: string;
  focal_x: number;
  focal_y: number;
}

interface BlockBase {
  id: string;
  background: Background;
  spacing: Spacing;
  hide_on_mobile: boolean;
  /** Editor preview only (F023): texts shown in French because the English one is empty. */
  fallback?: string[];
}

export interface HeroBlock extends BlockBase {
  type: 'hero';
  /** Fixed photo (`image`) or carousel (`images`), F024. */
  mode: 'image' | 'carousel';
  image: PublicImage | null;
  images: PublicImage[];
  autoplay: boolean;
  /** Seconds between two photos of the carousel. */
  interval: number;
  title: string;
  subtitle: string;
  button_label: string;
  button_link: string | null;
  align: Align;
  height: 'small' | 'medium' | 'large';
  darken: number;
}

export interface TextBlock extends BlockBase {
  type: 'text';
  body: string;
  width: 'narrow' | 'wide';
  align: Align;
}

export interface TextImageBlock extends BlockBase {
  type: 'text_image';
  body: string;
  image: PublicImage | null;
  image_position: 'left' | 'right';
  ratio: '50-50' | '33-67';
}

export interface ColumnsBlock extends BlockBase {
  type: 'columns';
  items: { title: string; body: string }[];
  /** Text alignment of every column (F002-S11). */
  align: Align;
}

export interface GalleryBlock extends BlockBase {
  type: 'gallery';
  images: PublicImage[];
  columns: number;
}

/** One photo with its caption (F024). */
export interface ImageBlock extends BlockBase {
  type: 'image';
  image: PublicImage | null;
  width: 'narrow' | 'wide' | 'full';
}

/** Photos that scroll (F024). */
export interface CarouselBlock extends BlockBase {
  type: 'carousel';
  images: PublicImage[];
  height: 'small' | 'medium' | 'large';
  autoplay: boolean;
  interval: number;
}

/** Public calendar with the nightly price and the quote (F004). */
export interface AvailabilityBlock extends BlockBase {
  type: 'availability';
  /** Months side by side on a computer (1 to 3). */
  months: number;
}

/** Contact form (F017): no setting. */
export interface ContactBlock extends BlockBase {
  type: 'contact';
}

/** Reviews chosen by the owners (F015). */
export interface ReviewsBlock extends BlockBase {
  type: 'reviews';
  /** Most reviews shown (1 to 30). */
  count: number;
  sources: ReviewSource[];
  averages: boolean;
  layout: 'list' | 'carousel';
}

/** A block with its texts already resolved in the page language by the API. */
export type PublicBlock =
  | HeroBlock
  | TextBlock
  | TextImageBlock
  | ColumnsBlock
  | GalleryBlock
  | ImageBlock
  | CarouselBlock
  | AvailabilityBlock
  | ContactBlock
  | ReviewsBlock;

/** Image of the sharing previews, at an absolute address (F028). */
export interface ShareImage {
  url: string;
  width: number;
  height: number;
  alt: string;
}

export interface PublicPage {
  lang: Lang;
  title: string;
  meta_description: string;
  /** Relative paths of the page in each language (language switch). */
  alternates: Record<Lang, string>;
  blocks: PublicBlock[];
  /** What the page tells search engines (F028, ADR-0030), absolute addresses from the API. */
  canonical_url?: string;
  alternate_urls?: Record<Lang | 'x-default', string>;
  /** `false` while search engines are kept out (`SEARCH_INDEXING`). */
  indexable?: boolean;
  share_image?: ShareImage | null;
  /** Structured data of the home page (schema.org `LodgingBusiness`), or `null`. */
  structured_data?: Record<string, unknown> | null;
}

export interface MenuItem {
  title: string;
  path: string;
}
