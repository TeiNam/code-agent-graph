import axios from 'axios';
import { getApiUrl } from '../config';

const client = axios.create({
    baseURL: `${getApiUrl()}/api/v2`,
    timeout: 1000,
});

export default client;
