import type { Label } from '../api';

/** A quest label: a fixed high-contrast colour pair plus its name. */
export function LabelChip({ label }: { label: Pick<Label, 'name' | 'color'> }) {
  return <span className={`label-chip label-${label.color}`}>{label.name}</span>;
}
