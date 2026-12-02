import client from './client';
import { cfg } from '../config';

const buildUrl = (id: number) => `/words/${id}/detail`;

export const listWords = async () => client.get('/words');

export async function deleteWord(id: number) {
    return client.delete<void>(
        `/words/${id}`,
    );
}

export async function streamWord(id: number) {
    const baseUrl = cfg.base;
    return fetch(`${baseUrl}/words/${id}/stream`, { method: 'POST' });
}

export async function refresh() {
    const base = client.getUri();
    return fetch(`${base}/words?fresh=1`);
}

export const wordDetail = async (id: number) => client.get(buildUrl(id));

export const external = async () => fetch('https://example.invalid/status');
