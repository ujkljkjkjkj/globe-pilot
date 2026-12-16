// SPDX-License-Identifier: GPL-3.0-or-later
//
// Country flags: bundled SVGs from flag-icons (MIT licence, see public/flags/LICENSE.txt), not
// emoji, because Windows doesn't draw flag emoji.

import { h } from './dom';

export function flag(countryCode: string | null | undefined, size: 'small' | 'large' = 'small') {
  const code = (countryCode ?? '').toLowerCase();
  if (!/^[a-z]{2}$/.test(code)) return h('span', { class: `flag flag-${size} flag-none`, 'aria-hidden': 'true' });
  const image = h('img', {
    class: `flag flag-${size}`,
    src: `/flags/${code}.svg`,
    alt: '',
    'aria-hidden': 'true',
    draggable: 'false',
  });
  // A country without a bundled flag shows a plain placeholder instead of a broken image.
  image.addEventListener('error', () => image.replaceWith(h('span', { class: `flag flag-${size} flag-none` })), {
    once: true,
  });
  return image;
}
