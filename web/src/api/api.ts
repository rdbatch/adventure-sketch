import { call, client, type S } from "./client";
import type { components } from "./schema";

export type ExtractionForm = components["parameters"]["ExtractionFormParam"];

// One thin function per operation. Types come from the generated schema.
const t = (tripId: string) => ({ path: { tripId } });

export const api = {
  countries: () => call(client.GET("/meta/countries")),
  searchCities: (q: string, limit = 8) => call(client.GET("/meta/cities", { params: { query: { q, limit } } })),
  me: () => call(client.GET("/me")),
  updateMe: (body: S["UserUpdate"]) => call(client.PUT("/me", { body })),
  setPicture: (image: string) => call(client.PUT("/me/picture", { body: { image } })),
  deletePicture: () => call(client.DELETE("/me/picture")),
  deleteMe: () => call(client.DELETE("/me")),
  companions: () => call(client.GET("/me/companions")),
  addCompanion: (email: string) => call(client.POST("/me/companions", { body: { email } })),
  removeCompanion: (companionId: string) => call(client.DELETE("/me/companions/{companionId}", { params: { path: { companionId } } })),
  addedBy: () => call(client.GET("/me/added-by")),
  stopAutoAddBy: (ownerId: string) => call(client.DELETE("/me/added-by/{ownerId}", { params: { path: { ownerId } } })),

  /** Sends one image (png or jpeg) as the raw body. The server returns the form fields it could read. */
  extract: (form: ExtractionForm, image: Blob, near?: string) =>
    call(
      client.POST("/extractions/{form}", {
        params: { path: { form }, query: near ? { near } : {} },
        // The generated type for a binary body is `string`; the blob goes out unchanged with its own content type.
        body: image as unknown as string,
        bodySerializer: (b) => b as BodyInit,
        headers: { "Content-Type": image.type },
      }),
    ),

  trips: () => call(client.GET("/trips", { params: { query: { limit: 100 } } })),
  createTrip: (body: S["TripCreate"]) => call(client.POST("/trips", { body })),
  trip: (id: string) => call(client.GET("/trips/{tripId}", { params: t(id) })),
  updateTrip: (id: string, body: S["TripUpdate"]) => call(client.PATCH("/trips/{tripId}", { params: t(id), body })),
  deleteTrip: (id: string) => call(client.DELETE("/trips/{tripId}", { params: t(id) })),
  leaveTrip: (id: string) => call(client.POST("/trips/{tripId}/leave", { params: t(id) })),
  today: (id: string) => call(client.GET("/trips/{tripId}/today", { params: t(id) })),

  createStop: (id: string, body: S["StopInput"]) => call(client.POST("/trips/{tripId}/stops", { params: t(id), body })),
  updateStop: (id: string, stopId: string, body: S["StopUpdate"]) =>
    call(client.PATCH("/trips/{tripId}/stops/{stopId}", { params: { path: { tripId: id, stopId } }, body })),
  deleteStop: (id: string, stopId: string) =>
    call(client.DELETE("/trips/{tripId}/stops/{stopId}", { params: { path: { tripId: id, stopId } } })),

  createItem: (id: string, stopId: string, body: S["ItemInput"]) =>
    call(client.POST("/trips/{tripId}/stops/{stopId}/items", { params: { path: { tripId: id, stopId } }, body })),
  updateItem: (id: string, stopId: string, itemId: string, body: S["ItemUpdate"]) =>
    call(client.PATCH("/trips/{tripId}/stops/{stopId}/items/{itemId}", { params: { path: { tripId: id, stopId, itemId } }, body })),
  deleteItem: (id: string, stopId: string, itemId: string) =>
    call(client.DELETE("/trips/{tripId}/stops/{stopId}/items/{itemId}", { params: { path: { tripId: id, stopId, itemId } } })),

  createLodging: (id: string, body: S["LodgingInput"]) => call(client.POST("/trips/{tripId}/lodgings", { params: t(id), body })),
  updateLodging: (id: string, lodgingId: string, body: S["LodgingUpdate"]) =>
    call(client.PATCH("/trips/{tripId}/lodgings/{lodgingId}", { params: { path: { tripId: id, lodgingId } }, body })),
  deleteLodging: (id: string, lodgingId: string) =>
    call(client.DELETE("/trips/{tripId}/lodgings/{lodgingId}", { params: { path: { tripId: id, lodgingId } } })),

  createLeg: (id: string, body: S["LegInput"]) => call(client.POST("/trips/{tripId}/legs", { params: t(id), body })),
  updateLeg: (id: string, legId: string, body: S["LegUpdate"]) =>
    call(client.PATCH("/trips/{tripId}/legs/{legId}", { params: { path: { tripId: id, legId } }, body })),
  deleteLeg: (id: string, legId: string) =>
    call(client.DELETE("/trips/{tripId}/legs/{legId}", { params: { path: { tripId: id, legId } } })),

  putDay: (id: string, date: string, body: S["DayInput"]) =>
    call(client.PUT("/trips/{tripId}/days/{date}", { params: { path: { tripId: id, date } }, body })),
  createEntry: (id: string, date: string, body: S["DayEntryInput"]) =>
    call(client.POST("/trips/{tripId}/days/{date}/entries", { params: { path: { tripId: id, date } }, body })),
  updateEntry: (id: string, date: string, entryId: string, body: S["DayEntryUpdate"]) =>
    call(client.PATCH("/trips/{tripId}/days/{date}/entries/{entryId}", { params: { path: { tripId: id, date, entryId } }, body })),
  deleteEntry: (id: string, date: string, entryId: string) =>
    call(client.DELETE("/trips/{tripId}/days/{date}/entries/{entryId}", { params: { path: { tripId: id, date, entryId } } })),

  members: (id: string) => call(client.GET("/trips/{tripId}/members", { params: t(id) })),
  addMember: (id: string, body: S["MemberAdd"]) => call(client.POST("/trips/{tripId}/members", { params: t(id), body })),
  updateMember: (id: string, memberId: string, role: "editor" | "viewer") =>
    call(client.PATCH("/trips/{tripId}/members/{memberId}", { params: { path: { tripId: id, memberId } }, body: { role } })),
  removeMember: (id: string, memberId: string) =>
    call(client.DELETE("/trips/{tripId}/members/{memberId}", { params: { path: { tripId: id, memberId } } })),
  invites: (id: string) => call(client.GET("/trips/{tripId}/invites", { params: t(id) })),
  createInvite: (id: string, body: S["InviteCreate"]) => call(client.POST("/trips/{tripId}/invites", { params: t(id), body })),
  revokeInvite: (id: string, inviteId: string) =>
    call(client.DELETE("/trips/{tripId}/invites/{inviteId}", { params: { path: { tripId: id, inviteId } } })),
  acceptInvite: (token: string) => call(client.POST("/invites/{token}/accept", { params: { path: { token } } })),

  shareLinks: (id: string) => call(client.GET("/trips/{tripId}/share-links", { params: t(id) })),
  createShareLink: (id: string, body: S["ShareLinkCreate"]) => call(client.POST("/trips/{tripId}/share-links", { params: t(id), body })),
  revokeShareLink: (id: string, linkId: string) =>
    call(client.DELETE("/trips/{tripId}/share-links/{linkId}", { params: { path: { tripId: id, linkId } } })),

  briefing: (id: string, stopId: string) =>
    call(client.GET("/trips/{tripId}/stops/{stopId}/briefing", { params: { path: { tripId: id, stopId } } })),

  shared: (token: string) => call(client.GET("/shared/{token}", { params: { path: { token } } })),
  sharedToday: (token: string) => call(client.GET("/shared/{token}/today", { params: { path: { token } } })),
  sharedBriefing: (token: string) => call(client.GET("/shared/{token}/briefing", { params: { path: { token } } })),
};
