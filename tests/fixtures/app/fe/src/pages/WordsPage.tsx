import { listWords } from '../api/word';
import { helper } from './shared';
import { thing } from '@/missing/alias';

export const WordsPage = () => <div onClick={() => listWords()}>{helper}{thing}</div>;
