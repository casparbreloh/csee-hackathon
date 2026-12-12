import { Badge } from '@mantine/core';
import { purchaseReasons, type PurchaseDiagnostic } from './observation';

export function PurchaseBadge({ diagnostic }: { diagnostic: PurchaseDiagnostic }) {
  const held = diagnostic.status === 'held';
  return <Badge variant="light" color={held ? 'yellow' : 'teal'} size="sm" tt="none">
    {held ? `Hold: ${purchaseReasons[diagnostic.reason]}` : 'Trigger: Request and file IDs match'}
  </Badge>;
}
