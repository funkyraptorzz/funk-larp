// Where a ray begins on its way: never behind its origin. Direct3D leaves that undefined, and the card may not come back from it; the console starts
// at the origin then. (What is no number stays that, for the test in front of the ray.)
float begins(float t)
{
    precise float from = (t < 0.0f) ? 0.0f : t;
    return from;
}
