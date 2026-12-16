import { ChangeDetectionStrategy, Component, input } from '@angular/core';

import { PublicBlock } from '../../data-access/pages.models';
import { AvailabilityBlockView } from './availability-block';
import { BlockFrame } from './block-frame';
import {
  CarouselBlockView,
  ColumnsBlockView,
  GalleryBlockView,
  HeroBlockView,
  ImageBlockView,
  TextBlockView,
  TextImageBlockView,
} from './blocks';
import { ContactBlockView } from './contact-block';
import { ReviewsBlockView } from './reviews-block';

/**
 * Block registry (ADR-0009): picks the component of each block type. A new block type is a
 * new component plus one case here; the page component does not change.
 */
@Component({
  selector: 'app-block-renderer',
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [
    BlockFrame,
    HeroBlockView,
    TextBlockView,
    TextImageBlockView,
    ColumnsBlockView,
    GalleryBlockView,
    ImageBlockView,
    CarouselBlockView,
    AvailabilityBlockView,
    ContactBlockView,
    ReviewsBlockView,
  ],
  template: `
    @let b = block();
    @if (b.type === 'hero') {
      <app-hero-block
        [block]="b"
        [priority]="priority()"
        [class]="b.hide_on_mobile ? '@max-3xl:hidden' : ''"
      />
    } @else {
      <app-block-frame
        [background]="b.background"
        [spacing]="b.spacing"
        [hideOnMobile]="b.hide_on_mobile"
      >
        @switch (b.type) {
          @case ('text') {
            <app-text-block [block]="b" />
          }
          @case ('text_image') {
            <app-text-image-block [block]="b" [priority]="priority()" />
          }
          @case ('columns') {
            <app-columns-block [block]="b" />
          }
          @case ('gallery') {
            <app-gallery-block [block]="b" [priority]="priority()" />
          }
          @case ('image') {
            <app-image-block [block]="b" [priority]="priority()" />
          }
          @case ('carousel') {
            <app-carousel-block [block]="b" [priority]="priority()" />
          }
          @case ('availability') {
            <app-availability-block [block]="b" />
          }
          @case ('contact') {
            <app-contact-block />
          }
          @case ('reviews') {
            <app-reviews-block [block]="b" />
          }
        }
      </app-block-frame>
    }
  `,
})
export class BlockRenderer {
  readonly block = input.required<PublicBlock>();
  /** This block holds the first image of the page: load it at once (F003). */
  readonly priority = input(false);
}

/** Index of the first block showing an image, or -1. */
export function firstImageBlock(blocks: readonly PublicBlock[]): number {
  return blocks.findIndex(
    (block) =>
      (block.type === 'hero' &&
        (block.mode === 'carousel' ? block.images.length > 0 : block.image !== null)) ||
      ((block.type === 'text_image' || block.type === 'image') && block.image !== null) ||
      ((block.type === 'gallery' || block.type === 'carousel') && block.images.length > 0),
  );
}
