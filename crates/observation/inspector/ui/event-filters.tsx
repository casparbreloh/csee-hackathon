import { ActionIcon, Select, TextInput } from '@mantine/core';
import { IconSearch, IconX } from '@tabler/icons-react';
import { sourceLabel } from './observation';
import { emptyFilters, type Filters } from './use-inspector';

export function EventFilters({ filters, apps, kinds, onChange }: { filters: Filters; apps: string[]; kinds: string[]; onChange(filters: Filters): void }) {
  const choices = (values: string[], selected: string | null) => [...new Set(selected ? [...values, selected] : values)].sort((a, b) => a.localeCompare(b));
  return <section className="mb-5 flex flex-wrap items-center gap-2.5" aria-label="Event filters">
    <TextInput className="w-full sm:max-w-120 sm:flex-1" aria-label="Search events" placeholder="Search events…" leftSection={<IconSearch size={16}/>} value={filters.search} onChange={event => onChange({ ...filters, search: event.currentTarget.value })}/>
    <Select className="w-36 lg:w-44" aria-label="Filter by app" placeholder="All apps" data={choices(apps, filters.app)} value={filters.app} onChange={app => onChange({ ...filters, app })} clearable/>
    <Select className="w-42 lg:w-49" aria-label="Filter by event type" placeholder="All event types" data={choices(kinds, filters.kind)} value={filters.kind} onChange={kind => onChange({ ...filters, kind })} clearable/>
    <Select className="w-36" aria-label="Filter by source" placeholder="All sources" data={[{ value: 'live_macos', label: sourceLabel }]} value={filters.source} onChange={source => onChange({ ...filters, source })} clearable/>
    {Object.values(filters).some(Boolean) && <ActionIcon aria-label="Reset filters" variant="subtle" color="gray" onClick={() => onChange(emptyFilters)}><IconX size={16}/></ActionIcon>}
  </section>;
}
