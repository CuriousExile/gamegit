package a

func F(x int) int64 { return int64(uint32(int(x))) + int64(len("ab")) }
