-- The sample shop. Everyone and everything in it is made up, and example.com takes no mail.
--
-- `temp.start` holds one day, the day the file is written. The orders are of the 26 weeks before
-- it, so that "last week" has an answer. `mix` turns a number into one that looks picked by
-- chance, and is the same each time.

CREATE TABLE customers (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  email TEXT NOT NULL UNIQUE,
  country TEXT NOT NULL,
  joined_at DATETIME NOT NULL
);

CREATE TABLE products (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  category TEXT NOT NULL,
  price_cents INTEGER NOT NULL CHECK (price_cents > 0),
  in_stock INTEGER NOT NULL CHECK (in_stock >= 0),
  on_sale BOOLEAN NOT NULL DEFAULT 1 CHECK (on_sale IN (0, 1))
);

CREATE TABLE orders (
  id INTEGER PRIMARY KEY,
  customer_id INTEGER NOT NULL REFERENCES customers (id),
  status TEXT NOT NULL CHECK (status IN ('paid', 'sent', 'delivered', 'cancelled')),
  ordered_at DATETIME NOT NULL
);

CREATE TABLE order_items (
  order_id INTEGER NOT NULL REFERENCES orders (id),
  product_id INTEGER NOT NULL REFERENCES products (id),
  quantity INTEGER NOT NULL CHECK (quantity > 0),
  price_cents INTEGER NOT NULL CHECK (price_cents > 0),
  PRIMARY KEY (order_id, product_id)
);

CREATE INDEX orders_by_customer ON orders (customer_id);
CREATE INDEX orders_by_day ON orders (ordered_at);
CREATE INDEX order_items_by_product ON order_items (product_id);

CREATE VIEW weekly_sales AS
SELECT
  date(o.ordered_at, 'weekday 0', '-6 days') AS week_start,
  count(DISTINCT o.id) AS orders,
  sum(i.quantity * i.price_cents) AS sales_cents
FROM orders AS o
JOIN order_items AS i ON i.order_id = o.id
WHERE o.status <> 'cancelled'
GROUP BY week_start;

INSERT INTO products (id, name, category, price_cents, in_stock, on_sale) VALUES
  (1, 'House blend, 250 g', 'Coffee', 890, 142, 1),
  (2, 'Dark roast, 250 g', 'Coffee', 940, 87, 1),
  (3, 'Decaf, 250 g', 'Coffee', 980, 34, 1),
  (4, 'Green tea, 100 g', 'Tea', 760, 58, 1),
  (5, 'Mountain herbs, 80 g', 'Tea', 640, 0, 1),
  (6, 'Earl Grey, 100 g', 'Tea', 720, 96, 1),
  (7, 'Stoneware mug', 'Cups', 1650, 41, 1),
  (8, 'Espresso cup, set of 2', 'Cups', 1890, 23, 1),
  (9, 'Travel cup', 'Cups', 2450, 12, 1),
  (10, 'Hand grinder', 'Tools', 5900, 9, 1),
  (11, 'Pour-over dripper', 'Tools', 2750, 17, 1),
  (12, 'Filter papers, 100', 'Tools', 490, 210, 1),
  (13, 'Milk frother', 'Tools', 3400, 4, 0);

CREATE TEMP TABLE mix AS
WITH RECURSIVE n (id) AS (
  SELECT 1
  UNION ALL
  SELECT id + 1 FROM n WHERE id < 6000
)
SELECT
  id,
  ((id * (id + 7919) * 1103515245 + 12345) & 2147483647) >> 12 AS a,
  ((id * (id + 104729) * 214013 + 2531011) & 2147483647) >> 9 AS b,
  ((id * (id + 1299709) * 69069 + 907633385) & 2147483647) >> 11 AS c
FROM n;
CREATE UNIQUE INDEX temp.mix_by_id ON mix (id);

CREATE TEMP TABLE first_names (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
INSERT INTO first_names (name) VALUES
  ('Ana'), ('Luka'), ('Maja'), ('Jonas'), ('Elena'), ('Marco'), ('Sofie'), ('Tim'), ('Nina'),
  ('Paul'), ('Lea'), ('Oskar'), ('Ivana'), ('Felix'), ('Clara'), ('Noah');
CREATE TEMP TABLE last_names (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
INSERT INTO last_names (name) VALUES
  ('Novak'), ('Huber'), ('Rossi'), ('Weber'), ('Kovac'), ('Bianchi'), ('Gruber'), ('Zupan'),
  ('Klein'), ('Moretti'), ('Berger'), ('Horvat'), ('Wagner'), ('Ferri'), ('Mayer');
CREATE TEMP TABLE countries (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
INSERT INTO countries (name) VALUES
  ('Slovenia'), ('Slovenia'), ('Slovenia'), ('Austria'), ('Austria'), ('Italy'), ('Italy'),
  ('Germany'), ('Germany'), ('Croatia');

-- How often each product is picked. Coffee sells best.
CREATE TEMP TABLE shelf (id INTEGER PRIMARY KEY, product_id INTEGER NOT NULL);
INSERT INTO shelf (product_id) VALUES
  (1), (1), (1), (1), (1), (2), (2), (2), (2), (3), (3), (4), (4), (5), (6), (6), (6), (7), (7), (8),
  (9), (10), (11), (12), (12), (12), (13);

-- One customer every 42 hours, the first one 420 days ago. No name comes twice.
INSERT INTO customers (id, name, email, country, joined_at)
SELECT
  m.id,
  f.name || ' ' || l.name,
  lower(f.name) || '.' || lower(l.name) || '@example.com',
  c.name,
  datetime(s.day, '-420 days', '+' || ((m.id - 1) * 42) || ' hours', '+' || (m.b % 60) || ' minutes')
FROM temp.start AS s
JOIN temp.mix AS m ON m.id <= 240
JOIN temp.first_names AS f ON f.id = 1 + (m.id - 1) % 16
JOIN temp.last_names AS l ON l.id = 1 + (m.id - 1) % 15
JOIN temp.countries AS c ON c.id = 1 + m.a % 10;

-- A little more from week to week. An order is by someone who had joined before it.
INSERT INTO orders (id, customer_id, status, ordered_at)
WITH
  weeks (week, orders) AS (
    SELECT m.id, 30 + m.id + m.a % 9 FROM temp.mix AS m WHERE m.id <= 26
  ),
  placed (days_ago, minute, pick, fate) AS (
    SELECT 7 * (27 - w.week) - m.a % 7, 420 + m.b % 900, m.c, m.b
    FROM weeks AS w
    JOIN temp.mix AS m ON m.id > w.week * 100 AND m.id <= w.week * 100 + w.orders
  )
SELECT
  1000 + row_number() OVER (ORDER BY p.days_ago DESC, p.minute, p.pick),
  1 + p.pick % ((420 - p.days_ago) * 4 / 7),
  CASE
    WHEN p.fate % 19 = 0 THEN 'cancelled'
    WHEN p.days_ago <= 2 THEN 'paid'
    WHEN p.days_ago <= 5 THEN 'sent'
    ELSE 'delivered'
  END,
  datetime(s.day, '-' || p.days_ago || ' days', '+' || p.minute || ' minutes')
FROM placed AS p
JOIN temp.start AS s;

-- One to three products in each order, at the price of today.
INSERT INTO order_items (order_id, product_id, quantity, price_cents)
SELECT o.id, p.id, 1 + (m.a + line.id) % 3, p.price_cents
FROM orders AS o
JOIN temp.mix AS m ON m.id = o.id
JOIN temp.mix AS line ON line.id <= 1 + m.b % 3
JOIN temp.shelf AS s ON s.id = 1 + (m.c + line.id * 5) % (SELECT count(*) FROM temp.shelf)
JOIN products AS p ON p.id = s.product_id
WHERE true
ON CONFLICT DO NOTHING;
