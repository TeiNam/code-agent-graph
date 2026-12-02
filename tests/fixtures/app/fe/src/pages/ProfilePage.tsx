import { getMe } from '../api/auth';
import { helper } from './shared';

export const ProfilePage = () => <div onClick={() => getMe()}>{helper}</div>;
