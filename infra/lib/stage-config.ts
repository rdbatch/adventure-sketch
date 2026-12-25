import type { Stage } from "./adventure-sketch-stack";

export interface StageConfig {
  /** Public host name (not secret). Set: a certificate is requested in us-east-1 (CertStack). */
  domainName?: string;
  /** Attach the certificate and the alias to CloudFront and make the domain the app's base URL. Set only after the
   * certificate is ISSUED (the owner has added the validation CNAME), or the distribution update fails. */
  attachDomain?: boolean;
}

export const STAGE_CONFIG: Record<Stage, StageConfig> = {
  dev: { domainName: "dev.adventuresketch.app", attachDomain: true },
  prod: { domainName: "adventuresketch.app", attachDomain: true},
};
