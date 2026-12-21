import { projectMessage, type ImagePreviews, type Message, type TransportOptions } from '@boite/contracts';
import type { AttachmentPreviewLookup } from '../journal/attachment-previews.ts';
import type { HydrateOptions } from '../journal/part-blobs.ts';

/**
 * One message as the client receives it (`projectMessage`), for the journal's
 * page budgets and its frame check. Every read bound for a client passes one,
 * even with nothing compacted: internal reads pass none and are neither
 * measured nor refused. `previews` gives a deferred picture its blur.
 */
export function transportProjection(options: TransportOptions, previews?: ImagePreviews): (message: Message) => Message {
  return message => projectMessage(message, options, previews);
}

export function pageTransport(options: TransportOptions, previews?: AttachmentPreviewLookup): HydrateOptions & { project: ReturnType<typeof transportProjection> } {
  const project = transportProjection(options, previews);
  return {
    ...options, toolPreviews: !!(options.compactTools || options.compactToolParts), attachmentPreviews: previews,
    project(message) {
      // Only outgoing pages carry the derived blur. Keep stored rows and resume proofs stable.
      if (!previews || !options.compactImages) return project(message);
      let parts: Message['parts'] | undefined;
      message.parts.forEach((part, index) => {
        if (part.type !== 'artifact' || part.preview) return;
        const preview = previews(message.id, index, part);
        if (preview) (parts ??= message.parts.slice())[index] = { ...part, preview };
      });
      return project(parts ? { ...message, parts } : message);
    },
  };
}
