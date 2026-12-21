# Interpreter only: globals, locals, arithmetic, comparisons, branches,
# calls, subscripts, and list, dict and set work. No world actions.
SIZE = 32
WEIGHTS = [1, 3, 5, 7, 9, 11, 13, 15]
TABLE = {}
for i in range(64):
	TABLE[i] = i * i % 17

def score(a, b):
	if a > b:
		return a - b
	return b - a + WEIGHTS[a % 8]

def mix(n):
	total = 0
	i = 0
	while i < n:
		x = i % SIZE
		y = (i * 7) % SIZE
		total += score(x, y)
		if TABLE[i % 64] > 8:
			total -= 1
		else:
			total += 2
		i += 1
	return total

def collections(n):
	values = []
	for i in range(n):
		values.append((i * 13) % 101)
	seen = set()
	counts = {}
	repeats = 0
	for v in values:
		if v in seen:
			repeats += 1
			counts[v] += 1
		else:
			seen.add(v)
			counts[v] = 1
	pairs = []
	for k in counts:
		pairs.append((k, counts[k]))
	return repeats + len(pairs)

def fib(n):
	if n < 2:
		return n
	return fib(n - 1) + fib(n - 2)

result = 0
for step in range(100):
	result += mix(3000)
	result += collections(1500)
	result += fib(14)
quick_print(result)
