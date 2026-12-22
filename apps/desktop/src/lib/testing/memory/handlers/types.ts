import type { Request, RequestKind, RequestOf, ResponseOf } from "@mirno/contracts";
import type { MemoryService } from "../../memory-transport";

export type Handler<K extends RequestKind> = (
  service: MemoryService,
  request: RequestOf<K>,
) => ResponseOf<K> | Promise<ResponseOf<K>>;

/** One answer for every kind of request. A new kind in the contract fails the type check here. */
export type Handlers = { [K in RequestKind]: Handler<K> };

export type { Request };
