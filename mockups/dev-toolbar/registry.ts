export type Choice = { value: string; label: string };
export type Toggle = { id: string; label: string; defaultValue?: boolean };
export type MockupPage = {
  id: string;
  label: string;
  path: string;
  revision: string;
  status: 'in-review' | 'approved' | 'superseded';
  approvedVariant?: string;
  variants: Choice[];
  states: Choice[];
  options?: { id: string; label: string; choices: Choice[] }[];
  toggles: Toggle[];
};

// Register pages here; the toolbar derives its controls and preview URL from this list.
export const mockupPages: MockupPage[] = [
  {
    id: 'event-inspector', label: 'Event inspector', path: '/event-inspector/', revision: '1', status: 'approved', approvedVariant: 'default',
    variants: [{ value: 'default', label: 'Default' }],
    states: [{ value: 'normal', label: 'Normal' }, { value: 'empty', label: 'Empty' }, { value: 'error', label: 'Error' }],
    toggles: [],
  },
];

export type Selection = { page: string; variant: string; state: string; options: Record<string, string>; toggles: Record<string, boolean> };
function choice(value: string | null, choices: Choice[]) {
  return choices.find(item => item.value === value)?.value ?? choices[0]!.value;
}
export function readSelection(search: string): Selection {
  const params = new URLSearchParams(search);
  const page = mockupPages.find(item => item.id === params.get('page')) ?? mockupPages[0]!;
  return {
    page: page.id, variant: choice(params.get('variant'), page.variants), state: choice(params.get('state'), page.states),
    options: Object.fromEntries((page.options ?? []).map(option => [option.id, choice(params.get(option.id), option.choices)])),
    toggles: Object.fromEntries(page.toggles.map(toggle => [toggle.id, params.has(toggle.id) ? params.get(toggle.id) === '1' : !!toggle.defaultValue])),
  };
}
export function selectionParams(selection: Selection) {
  return new URLSearchParams({ page: selection.page, variant: selection.variant, state: selection.state, ...selection.options, ...Object.fromEntries(Object.entries(selection.toggles).map(([id, value]) => [id, value ? '1' : '0'])) });
}
export function previewUrl(selection: Selection) {
  const page = mockupPages.find(item => item.id === selection.page)!;
  const params = selectionParams(selection);
  params.delete('page'); params.delete('variant');
  params.set('concept', selection.variant);
  params.set('embed', '1');
  return `${page.path}?${params}`;
}
