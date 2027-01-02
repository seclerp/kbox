const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => [...document.querySelectorAll(selector)];
const calm = matchMedia('(prefers-reduced-motion: reduce)');

/** Marks the item at `index` with the `on` class and clears the others. */
function light(items, index) {
  items.forEach((item, i) => item.classList.toggle('on', i === index));
}

// Logo: the browser scrolls it with the page (`position: sticky`), so it also follows overscroll.
// Only its size, side shift and gear depend on scrollY here.
const DOCKED_WIDTH = 80;
const DOCKED_INSET = 7; // empty space left of the "k" at the docked size
const logo = $('.logo');
const gear = $('.gear');
const header = $('.top');
const page = $('.page');
let way;
let shift;
let docked;

function measureLogo() {
  const px = (element, property) => parseFloat(getComputedStyle(element)[property]);
  way = header.offsetHeight + px(page, 'paddingTop') - px(logo, 'top');
  shift = px(header, 'paddingLeft') - DOCKED_INSET - logo.offsetLeft - page.offsetLeft;
  docked = DOCKED_WIDTH / logo.offsetWidth;
  placeLogo();
}

function placeLogo() {
  let progress = Math.min(1, Math.max(0, scrollY / way));
  if (calm.matches) progress = Math.floor(progress);
  logo.style.transform = `translateX(${shift * progress}px) scale(${1 + (docked - 1) * progress})`;
  // Three of the seven teeth, so the gear ends in the pose it started in.
  gear.style.transform = `rotate(${calm.matches ? 0 : (progress * 360 * 3) / 7}deg)`;
}

addEventListener('scroll', placeLogo, { passive: true });
addEventListener('resize', measureLogo);
calm.addEventListener('change', placeLogo);
measureLogo();

// Install tabs and the build list in the header follow each other.
const tabs = $$('[role=tab]');
const panels = $$('[role=tabpanel]');
const build = $('#build');
const download = $('#download');
const firstLaunch = $('#first-launch');
const agentString = navigator.userAgent;
const handheld = /Android|iPhone|iPad|iPod|Mobile/.test(agentString)
  || (agentString.includes('Macintosh') && navigator.maxTouchPoints > 1); // iPadOS says it's a Mac

function openTab(name) {
  const index = panels.findIndex((panel) => panel.id === name);
  light(panels, index);
  tabs.forEach((tab, i) => {
    tab.setAttribute('aria-selected', i === index);
    tab.tabIndex = i === index ? 0 : -1;
  });
}

function pickSystem(name) {
  openTab(name);
  const options = [...build.options];
  if (options.some((option) => option.dataset.tab === name) && build.selectedOptions[0].dataset.tab !== name) {
    build.selectedIndex = options.findIndex((option) => option.dataset.tab === name);
  }
  // A desktop archive is useless on a phone, so there the button keeps pointing at the install block.
  if (!handheld) download.href = build.value;
}

tabs.forEach((tab, i) => {
  tab.addEventListener('click', () => pickSystem(panels[i].id));
  tab.addEventListener('keydown', (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    const next = (i + step + tabs.length) % tabs.length;
    pickSystem(panels[next].id);
    tabs[next].focus();
  });
});
build.addEventListener('change', () => pickSystem(build.selectedOptions[0].dataset.tab));
download.addEventListener('click', () => {
  firstLaunch.hidden = handheld || build.selectedOptions[0].dataset.tab !== 'macos';
});
firstLaunch.querySelector('button').addEventListener('click', () => { firstLaunch.hidden = true; });

if (agentString.includes('Windows')) pickSystem('windows');
else if (/Linux|X11/.test(agentString) && !handheld) pickSystem('linux');
else pickSystem('macos');

// Copy buttons say "copied" only when the clipboard took the text.
function copyOnClick(button, label, text, done) {
  const idle = label.textContent;
  button.addEventListener('click', async () => {
    await navigator.clipboard.writeText(text);
    label.textContent = done;
    setTimeout(() => { label.textContent = idle; }, 1200);
  });
}

$$('[data-copy]').forEach((button) => {
  copyOnClick(button, button.querySelector('i'), button.querySelector('span').textContent, 'copied');
});
const copyPrompt = $('#copy-prompt');
copyOnClick(copyPrompt, copyPrompt, $('#setup-prompt span').textContent, 'Copied');

// One buffer. The results are recorded from real runs with Kotlin 2.5.0.
const NODE = 'node --enable-source-maps main.mjs';
const TARGETS = {
  jvm: { command: 'java -cp … MainKt', library: 'jar', files: [] },
  js: { command: NODE, library: 'klib', files: ['main.mjs'] },
  'wasm-js': { command: NODE, library: 'klib', files: ['main.wasm', 'main.mjs', 'main.js-builtins.mjs', 'main.import-object.mjs'] },
  'wasm-wasi': { command: NODE, library: 'klib', files: ['main.wasm', 'main.mjs'] },
};
const MODULES_STEP = 2;
const TARGET_STEP = 3;
const COMPILER_STEP = 4;
const steps = $$('.steps li');
const buffers = $$('.code ol');
const lab = $('.window');
const target = $('#target');
const sideBySide = matchMedia('(min-width: 821px) and (min-height: 680px)');
let step = 0;

function showResults() {
  const { command, library, files } = TARGETS[target.value];
  const modules = step >= MODULES_STEP ? ['lib', 'main'] : ['main'];
  $('#command').textContent = `> ${command}`;
  $('#files').textContent = [...modules.map((name) => `${name}.${library}`), ...files].join('\n');
}

function showStep(index) {
  step = index;
  light(steps, index);
  light(buffers, Math.min(index, buffers.length - 1));
  $('#compiler').textContent = index === COMPILER_STEP ? 'Local sources' : 'Kotlin 2.5.0';
  if (index < TARGET_STEP) target.value = 'js';
  else if (index === TARGET_STEP && target.value === 'js') target.value = 'wasm-js';
  showResults();
}

/** How far the middle of a step is from the middle of the window. */
function distance(item) {
  const box = item.getBoundingClientRect();
  return box.top + box.height / 2 - (parseFloat(getComputedStyle(lab).top) + lab.offsetHeight / 2);
}

function followScroll() {
  if (!sideBySide.matches) return;
  const distances = steps.map((item) => Math.abs(distance(item)));
  const nearest = distances.indexOf(Math.min(...distances));
  if (nearest !== step) showStep(nearest);
}

steps.forEach((item, i) => item.querySelector('button').addEventListener('click', () => {
  if (sideBySide.matches) scrollBy({ top: distance(item), behavior: calm.matches ? 'auto' : 'smooth' });
  else showStep(i);
}));
target.addEventListener('change', showResults);
addEventListener('scroll', followScroll, { passive: true });
followScroll();

// Window tour
const stops = $$('.tour li');
const spots = $$('.picture i');

function spotlight(index) {
  light(stops, index);
  light(spots, index);
}

stops.forEach((stop, i) => {
  for (const event of ['mouseenter', 'focusin', 'click']) stop.addEventListener(event, () => spotlight(i));
});
$('.tour ol').addEventListener('mouseleave', () => spotlight(-1));
$('.tour ol').addEventListener('focusout', () => spotlight(-1));
