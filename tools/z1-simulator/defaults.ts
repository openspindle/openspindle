import type { SimulatorOptions } from "./device.ts"

/** A Z1 as it leaves the factory: homed, T1 in, Makera's anchors, at the machine's speed. */
export const DEFAULT_SIMULATOR_OPTIONS: SimulatorOptions = {
  model: 3,
  atc: false,
  bedClean: false,
  homed: true,
  tool: 1,
  anchors: [-192.4, -194.3, 88.5, 45],
  lineMs: 2,
  speed: 1,
  noDoneSnapshot: false,
  failAtLine: null,
  dropLine: null,
  dropAcks: null,
  otherFile: false,
  estop: false,
  transfer: { md5Challenge: false, placeholderMd5: false, corrupt: false },
  truth: null,
}
