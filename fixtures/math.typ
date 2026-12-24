#set page(width: 15cm, height: 19cm, margin: 1.5cm)
#set text(size: 11pt)

= Estimating a slope

Let $f(x) = a x^2 + b x + c$. We can estimate the slope at $x$ by
measuring two values a small distance $h$ apart.

$ (f(x + h) - f(x))/h = 2 a x + b + a h $

When $h$ is small, the last term gets small too. For example, take
$a = 2$, $b = 1$, and $c = 0$.

== A numerical check

1. At $x = 3$ the slope is $13$.
+ With $h = 1/2$ the estimate is $14$.
+ With $h = 1/10$ it falls to $13.2$.

#set text(fill: rgb("#155489"))
$ h -> 0 => frac(f(x + h) - f(x), h) -> 2 a x + b $
