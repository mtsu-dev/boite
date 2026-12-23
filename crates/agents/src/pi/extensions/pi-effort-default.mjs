import * as sdk from '@mariozechner/pi-coding-agent';
import { install } from './pi-effort-run.mjs';

export default function boiteEffortDefault(pi) {
  install(pi, sdk.resolveCliModel);
}
