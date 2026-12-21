/** One read of an account's model list, shared by whoever asks for it while it runs. */
export interface ProbeRequest {
  request: Promise<void>; reportFailure: boolean; epoch: string; error?: unknown; mayReturnCache?: boolean;
  winner?: Promise<ProbeRequest>; replace?: (next: ProbeRequest) => void;
}

/** A draft needs the result of the winning read, even if a refresh replaced the lookup it joined. */
export async function validateProbe(probe: ProbeRequest): Promise<void> {
  probe.winner ??= new Promise((resolve, reject) => {
    probe.replace = resolve;
    void probe.request.then(() => resolve(probe), reject);
  });
  const winner = await probe.winner;
  if (winner !== probe) return validateProbe(winner);
  if (probe.error !== undefined) throw probe.error;
}
