import { tick } from 'svelte';
import { collapseMs } from './row-collapse';
import type { SlideDirection } from './screen-slide.svelte';

/** Follow the existing screen slide, which also handles reduced motion and browser-animated Back. */
export function carryTitle(direction: SlideDirection, header: HTMLElement, list: HTMLElement, machine: string, thread: string) {
  const title = () => header.querySelector<HTMLElement>('.title-text');
  const row = () => list.querySelector<HTMLElement>(`[data-machine-id="${CSS.escape(machine)}"][data-thread-id="${CSS.escape(thread)}"] .headline .title`);
  const push = direction === 'push';
  const source = push ? row() : title();
  const start = source?.getBoundingClientRect();
  if (!start?.width || start.bottom < 0 || start.top > innerHeight || !source) return;
  const text = source.textContent;
  let cancelled = false;
  let moving: HTMLElement | undefined;
  let hidden: Animation | undefined;
  void tick().then(() => {
    const target = push ? title() : row();
    if (cancelled || !target || !text || target.textContent !== text || !target.animate) return;
    const end = target.getBoundingClientRect();
    if (!end.width || end.bottom < 0 || end.top > innerHeight) return;
    const duration = collapseMs();
    if (!duration) return;
    const style = getComputedStyle(target);
    // The list itself starts a quarter-screen to the left on Back.
    const left = push ? end.left : end.left + list.offsetLeft - list.getBoundingClientRect().left;
    moving = document.createElement('span');
    moving.ariaHidden = 'true';
    moving.textContent = text;
    Object.assign(moving.style, { position: 'fixed', pointerEvents: 'none', zIndex: '4', top: end.top + 'px', left: left + 'px',
      width: end.width + 'px', font: style.font, color: style.color, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' });
    document.body.append(moving);
    hidden = target.animate([{ visibility: 'hidden' }, { visibility: 'hidden' }], duration);
    const flight = moving.animate([{ transform: `translate(${start.left - left}px, ${start.top - end.top}px)` }, { transform: 'none' }],
      { duration, easing: style.getPropertyValue('--motion-curve').trim() || 'ease-out' });
    flight.onfinish = () => moving?.remove();
  });
  return () => { cancelled = true; moving?.remove(); hidden?.cancel(); };
}
