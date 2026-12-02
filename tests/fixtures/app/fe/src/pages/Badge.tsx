import { getMe } from '../api/auth';

export function useBadge() {
    return getMe();
}

export default function Badge() {
    const me = useBadge();
    return <span>{String(me)}</span>;
}
