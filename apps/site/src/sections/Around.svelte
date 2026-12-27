<script lang="ts">
  import Shot from "../parts/Shot.svelte";

  const DRAWN = "(min-width: 1296px) 1200px, 100vw";
</script>

<section class="wide section" id="around">
  <div class="stack">
    <h2>Find your way through 276 tables.</h2>
    <p>
      Mirno draws a large database as a map of areas: tables that belong together, larger when they
      hold more. Open an area to see its tables. Click a table to keep only what it is connected to.
    </p>
  </div>
  <div class="shot">
    <Shot
      name="map"
      narrow
      drawn={DRAWN}
      alt="A map with 16 areas of a database, such as orders with 25 tables, products with 25 and users with 22. Lines show which areas are connected."
      caption="The map of a made-up shop. It follows the foreign keys and the names of the tables."
    />
  </div>
  <div class="stack row">
    <h3>Follow one row</h3>
    <p>
      An order opens as a card with its real values, next to its items and its customer. Click one
      of them and go on from there.
    </p>
  </div>
  <div class="shot">
    <Shot
      name="row"
      narrow
      drawn={DRAWN}
      alt="The order 1001 as a card with its customer, status and date. Arrows lead from two rows of order_items to the order, and from the order to the customer Clara Novak."
      caption="An order, its two items and its customer. Sample data."
    />
  </div>
</section>

<style>
  .shot {
    margin-top: 32px;
  }

  .row {
    gap: var(--mirno-space-3);
    margin-top: 56px;
  }

  h3 {
    font: 700 clamp(24px, 2.6vw, 34px) / 1.15 var(--mirno-font-display);
    letter-spacing: var(--mirno-tracking-section);
  }
</style>
