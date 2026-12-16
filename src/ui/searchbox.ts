// SPDX-License-Identifier: GPL-3.0-or-later
//
// The search box: countries and cities by name, with flags. "/" focuses it; arrow keys and Enter
// pick a result.

import { searchGlobe, type SearchResult, serverCountLabel } from '../search';
import type { Context } from './context';
import { h } from './dom';
import { flag } from './flag';

export function createSearchBox(ctx: Context): HTMLElement {
  let results: SearchResult[] = [];
  let active = 0;

  const input = h('input', {
    class: 'search-input',
    type: 'search',
    placeholder: 'Search a country or city   /',
    'aria-label': 'Search a country or city',
    autocomplete: 'off',
    spellcheck: 'false',
    role: 'combobox',
    'aria-expanded': 'false',
    'aria-controls': 'search-results',
  });
  const list = h('ul', { class: 'search-results', id: 'search-results', role: 'listbox' });

  const choose = (result: SearchResult) => {
    if (result.kind === 'city') ctx.openCity(result.city.key);
    else ctx.openCountry(result.countryCode);
    input.value = '';
    update();
    input.blur();
  };

  const draw = () => {
    list.replaceChildren(
      ...results.map((result, index) => {
        const isCountry = result.kind === 'country';
        const countryCode = isCountry ? result.countryCode : result.city.countryCode;
        const active_ = result.kind === 'city' ? result.city.activeServers : result.cities.reduce((n, c) => n + c.activeServers, 0);
        const total = result.kind === 'city' ? result.city.totalServers : result.cities.reduce((n, c) => n + c.totalServers, 0);
        const item = h(
          'li',
          {
            role: 'option',
            id: `search-result-${index}`,
            'aria-selected': String(index === active),
            class: index === active ? 'active' : '',
          },
          flag(countryCode),
          h(
            'span',
            { class: 'result-name' },
            isCountry ? result.countryName : result.city.cityName,
            !isCountry ? h('span', { class: 'muted' }, `, ${result.city.countryName}`) : null,
          ),
          h('span', { class: 'result-count muted' }, isCountry ? `${result.cities.length} ${result.cities.length === 1 ? 'city' : 'cities'}` : serverCountLabel(active_, total)),
        );
        item.addEventListener('mousedown', (event) => {
          event.preventDefault();
          choose(result);
        });
        return item;
      }),
    );
    list.hidden = results.length === 0;
    input.setAttribute('aria-expanded', String(results.length > 0));
    input.setAttribute('aria-activedescendant', results.length ? `search-result-${active}` : '');
  };

  const update = () => {
    results = searchGlobe(ctx.cities, input.value);
    active = 0;
    draw();
  };

  input.addEventListener('input', update);
  input.addEventListener('blur', () => {
    results = [];
    draw();
  });
  input.addEventListener('focus', update);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown' && results.length) {
      active = (active + 1) % results.length;
      draw();
    } else if (event.key === 'ArrowUp' && results.length) {
      active = (active - 1 + results.length) % results.length;
      draw();
    } else if (event.key === 'Enter' && results[active]) {
      choose(results[active]);
    } else if (event.key === 'Escape') {
      input.value = '';
      update();
      input.blur();
    } else {
      return;
    }
    event.preventDefault();
  });

  list.hidden = true;
  return h('div', { class: 'search' }, input, list);
}
