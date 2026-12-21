# World churn: grow a maze, walk it with the right-hand rule, take the
# treasure (which clears every maze cell), and repeat.
DIRECTIONS = [North, East, South, West]

def solve():
	facing = 0
	while get_entity_type() != Entities.Treasure:
		for turn in (1, 0, 3, 2):
			heading = (facing + turn) % 4
			if move(DIRECTIONS[heading]):
				facing = heading
				break
	harvest()

def grow():
	plant(Entities.Bush)
	use_item(Items.Weird_Substance, get_world_size() * 2 ** (num_unlocked(Unlocks.Mazes) - 1))

for round in range(150):
	grow()
	solve()
quick_print(num_items(Items.Gold))
